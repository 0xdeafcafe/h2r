use super::*;
use crate::geometry::{Mesh, Part, PartDef};

fn s(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

/// Valhalla's `riverworld_water_rough`: its picks, floats, textures and
/// animated values as the disc holds them
/// (docs/games/h3/notes/2026-12-06-water-shader-evidence.md).
fn riverworld() -> (Vec<(String, String)>, Vec<(String, [f32; 4])>, Vec<(String, Option<String>, i64)>, Vec<Animated>) {
    let picks = vec![
        s("waveshape", "default"),
        s("watercolor", "texture"),
        s("reflection", "static"),
        s("refraction", "dynamic"),
        s("bankalpha", "depth"),
        s("appearance", "default"),
        s("global_shape", "paint"),
        s("foam", "both"),
    ];
    let f = |n: &str, v: [f32; 4]| (n.to_owned(), v);
    let one = |n: &str, v: f32| f(n, [v; 4]);
    let floats = vec![
        one("slope_range_x", 0.5),
        one("slope_range_y", 0.4),
        f("wave_displacement_array", [1.0, 3.0, 0.0, 0.0]),
        one("time_warp", 0.0),
        f("wave_slope_array", [2.0, 2.0, 0.0, 0.0]),
        one("detail_slope_scale_x", 10.0),
        one("detail_slope_scale_y", 3.0),
        one("detail_slope_scale_z", 3.0),
        one("detail_slope_steepness", 0.5),
        one("watercolor_coefficient", 1.0),
        one("reflection_coefficient", 600.0),
        one("sunspot_cut", 0.01),
        one("shadow_intensity_mark", 0.5),
        one("refraction_texcoord_shift", 0.12),
        one("water_murkiness", 3.0),
        one("refraction_extinct_distance", 1000.0),
        one("minimal_wave_disturbance", 1.0),
        one("refraction_depth_dominant_ratio", 0.95),
        one("bankalpha_infuence_depth", 0.22),
        one("fresnel_coefficient", 0.1),
        f("water_diffuse", [0.066_666_67, 0.113_725_5, 0.137_254_91, 1.0]),
        f("foam_texture", [2.0, 1.0, 0.0, 0.0]),
        f("foam_texture_detail", [3.0, 1.5, 0.0, 0.0]),
        one("foam_height", 0.5),
        one("foam_pow", 2.0),
        one("displacement_range_x", 0.3),
        one("displacement_range_y", 0.2),
        one("displacement_range_z", 0.3),
        one("wave_height", 0.5),
        one("wave_height_aux", 0.6),
        one("choppiness_forward", 1.0),
        one("choppiness_backward", 0.5),
        one("choppiness_side", 0.4),
        one("wave_visual_damping_distance", 8.0),
    ];
    let t = |n: &str, p: &str, a: i64| (n.to_owned(), Some(p.to_owned()), a);
    let textures = vec![
        t("wave_displacement_array", "rasterizer\\water\\wave_test1\\wave_test1_displ_water", 0),
        t("global_shape_texture", "levels\\multi\\riverworld\\bitmaps\\riverworld_water_multipurpose", 17),
        t("wave_slope_array", "rasterizer\\water\\wave_test1\\wave_test1_slope_water", 0),
        t("watercolor_texture", "levels\\multi\\riverworld\\bitmaps\\riverworld_water_diffuse", 17),
        t("environment_map", "levels\\multi\\riverworld\\bitmaps\\z_cubemap_temp", 17),
        t("foam_texture", "levels\\multi\\riverworld\\bitmaps\\riverworld_water_foam_dif", 0),
        t("foam_texture_detail", "levels\\multi\\riverworld\\bitmaps\\riverworld_water_foam_dif", 0),
    ];
    let a = |p: &str, kind, period, to| Animated { parameter: p.into(), kind, period, from: 0.0, to };
    let animated = vec![
        a("time_warp", 0, 0.8, 1.0),
        a("wave_slope_array", 5, 30.0, -1.0),
        a("wave_slope_array", 6, 20.0, 1.0),
        a("time_warp_aux", 0, 1.2, 1.0),
        a("foam_texture", 5, 3.0, -1.0),
        a("foam_texture", 6, 22.0, -1.0),
        a("foam_texture_detail", 5, 3.0, -1.0),
        a("foam_texture_detail", 6, 22.0, 1.0),
    ];
    (picks, floats, textures, animated)
}

/// Valhalla's river reads into a look: its options, its values by slot,
/// its animation as periods and scrolls, and its seven maps with their
/// layouts.
#[test]
fn valhalla_s_river_reads_into_a_water_look() {
    let (picks, floats, textures, animated) = riverworld();
    let (l, paths, losses) = build("levels\\multi\\riverworld\\shaders\\riverworld_water_rough", &picks, &floats, &textures, &animated).unwrap();
    assert!(losses.is_empty(), "{losses:?}");
    assert_eq!(l.options, Options { global_shape: 1, foam: 3, reflection: 1, refraction: 1, bank_alpha: 1, watercolor: 1, no_dynamic_lights: false, cube_reflection: false });
    let p = &l.params;
    assert_eq!(p[param::SLOPE_RANGE..param::SLOPE_RANGE + 2], [0.5, 0.4]);
    assert_eq!(p[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4], [1.0, 3.0, 0.0, 0.0]);
    assert_eq!(p[param::CHOPPINESS..param::CHOPPINESS + 3], [1.0, 0.5, 0.4]);
    assert_eq!((p[param::FRESNEL_COEFFICIENT], p[param::REFLECTION_COEFFICIENT]), (0.1, 600.0));
    assert_eq!((p[param::TIME_WARP_PERIOD], p[param::TIME_WARP_AUX_PERIOD]), (0.8, 1.2));
    assert_eq!(p[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2], [-1.0 / 30.0, 1.0 / 20.0]);
    assert_eq!(p[param::FOAM_DETAIL_SCROLL..param::FOAM_DETAIL_SCROLL + 2], [-1.0 / 3.0, 1.0 / 22.0]);
    assert_eq!(paths.len(), 7);
    assert_eq!(l.maps[map::SLOPE].layout, Layout::Array);
    assert_eq!((l.maps[map::ENVIRONMENT].layout, l.maps[map::ENVIRONMENT].layers, l.maps[map::ENVIRONMENT].clamp), (Layout::Cube, 6, true));
    assert!(!l.maps[map::FOAM].clamp && l.maps[map::SHAPE].clamp);
    assert_eq!(l.maps[map::FOAM].key, l.maps[map::FOAM_DETAIL].key, "one bitmap, two maps");
}

/// A pick no decode covers, an unknown category and a value the picks
/// read that the template lacks refuse the look.
#[test]
fn a_water_look_no_decode_covers_is_refused() {
    let (picks, floats, textures, animated) = riverworld();
    let mut other = picks.clone();
    other[2] = s("reflection", "dynamic");
    assert!(build("w", &other, &floats, &textures, &animated).unwrap_err().contains("reflection=dynamic"));
    let mut extra = picks.clone();
    extra.push(s("ripples", "on"));
    assert!(build("w", &extra, &floats, &textures, &animated).is_err());
    let short: Vec<_> = floats.iter().filter(|(n, _)| n != "foam_pow").cloned().collect();
    assert!(build("w", &picks, &short, &textures, &animated).unwrap_err().contains("foam_pow"));
    // Depth-shaped water reads its influence depth.
    let mut depth = picks.clone();
    depth[6] = s("global_shape", "depth");
    assert!(build("w", &depth, &floats, &textures, &animated).unwrap_err().contains("globalshape_infuence_depth"));
}

/// The displacement array's translation (Sierra 117's rivers, types 5
/// and 6) is the main wave's scroll, not a loss.
#[test]
fn a_displacement_array_translation_scrolls_the_main_wave() {
    let (picks, floats, textures, mut animated) = riverworld();
    animated.push(Animated { parameter: "wave_displacement_array".into(), kind: 5, period: 30.0, from: 0.0, to: 1.0 });
    animated.push(Animated { parameter: "wave_displacement_array".into(), kind: 6, period: 40.0, from: 0.0, to: -1.0 });
    let (l, _, losses) = build("w", &picks, &floats, &textures, &animated).unwrap();
    assert!(losses.is_empty(), "{losses:?}");
    assert_eq!(l.params[param::DISPLACEMENT_SCROLL..param::DISPLACEMENT_SCROLL + 2], [1.0 / 30.0, -1.0 / 40.0]);
    assert_eq!(l.params[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2], [-1.0 / 30.0, 1.0 / 20.0], "the aux wave keeps its own");
}

/// An animated value the water does not read is named, not dropped.
#[test]
fn an_animated_value_the_water_does_not_read_is_named() {
    let (picks, floats, textures, mut animated) = riverworld();
    animated.push(Animated { parameter: "water_murkiness".into(), kind: 0, period: 2.0, from: 0.0, to: 1.0 });
    // A value held still (a constant function) is no animation.
    animated.push(Animated { parameter: "wave_height".into(), kind: 0, period: 5.0, from: 0.5, to: 0.5 });
    let (_, _, losses) = build("w", &picks, &floats, &textures, &animated).unwrap();
    assert_eq!(losses.len(), 1);
    assert!(losses[0].contains("water_murkiness"));
}

/// Stacked slices keep their order down the texture and each level is
/// the box mean of the one above, per slice, to one texel a slice.
#[test]
fn stacked_slices_mip_per_slice() {
    let slice = |v: u8| vec![v; 4 * 4 * 4];
    let mut two = slice(0);
    two[0..4].copy_from_slice(&[255; 4]);
    let levels = stacked(4, &[two, slice(100)]);
    assert_eq!(levels.len(), 3);
    assert_eq!(levels.iter().map(Vec::len).collect::<Vec<_>>(), [2 * 64, 2 * 16, 2 * 4]);
    // Slice 0's top-left 2x2 holds one 255 and three 0: a mean of 64.
    assert_eq!(levels[1][0], 64);
    assert_eq!(&levels[1][16..20], &[100; 4], "slice 1 starts after slice 0's 2x2");
    assert_eq!(&levels[2][4..8], &[100; 4]);
}

/// `v8u8` stores signed bytes: biased by 128 into red and green.
#[test]
fn v8u8_texels_are_biased_into_red_and_green() {
    let l = Level { level: 0, face: 0, width: 2, height: 1, format: Format::V8U8, data: vec![0, 127, 0x80, 0xff] };
    assert_eq!(rgba8(&l).unwrap(), vec![128, 255, 0, 255, 0, 127, 0, 255]);
}

/// A mesh's water part leaves it as a surface over the vertices it names,
/// renumbered, each with its water values; the other parts stay.
#[test]
fn a_water_part_leaves_its_mesh_as_a_surface() {
    let v = |x: f32| crate::geometry::Vertex { position: [x, 0.0, 0.0], lightmap: Some([x, 0.0]), ..Default::default() };
    let mut mesh = Mesh {
        vertices: (0..5).map(|i| v(i as f32)).collect(),
        parts: vec![
            Part { material: 0, kind: 0, triangles: vec![[0, 1, 2]] },
            Part { material: 1, kind: 0, triangles: vec![[2, 3, 4]] },
        ],
        water: vec![None, None, Some([2.0; 9]), Some([3.0; 9]), Some([4.0; 9])],
        ..Default::default()
    };
    let def = MeshDef {
        vertex_buffers: [-1; 8],
        index_buffer: -1,
        primitive: 3,
        parts: vec![
            PartDef { material: 0, kind: 0, index_start: 0, index_count: 3, water: false },
            PartDef { material: 1, kind: 0, index_start: 3, index_count: 3, water: true },
        ],
    };
    let out = split(&mut mesh, &def, 7, Some(2), &|m| format!("method {m}")).unwrap();
    assert_eq!(mesh.parts.len(), 1, "the water part leaves the mesh");
    assert_eq!(out.len(), 1);
    let w = &out[0];
    assert_eq!(w.method, "method 1");
    assert_eq!((w.surface.cluster, w.surface.page), (7, 2));
    assert_eq!(w.surface.triangles, vec![[0, 1, 2]]);
    assert_eq!(w.surface.vertices.iter().map(|v| v.water[0]).collect::<Vec<_>>(), [2.0, 3.0, 4.0]);
    // A water vertex the stream does not give refuses the mesh.
    let mut bad = Mesh { water: vec![None; 5], ..mesh.clone() };
    bad.parts.push(Part { material: 1, kind: 0, triangles: vec![[2, 3, 4]] });
    assert!(split(&mut bad, &def, 7, None, &|_| String::new()).is_err());
}

/// An instance's water surfaces are moved by the placement as its other
/// parts are baked: positions scaled, turned and moved, the frame turned,
/// the depth below the surface scaled; a mirrored basis turns the winding.
#[test]
fn an_instance_surface_is_transformed_by_its_placement() {
    let v = |x: f32| Vertex {
        position: [x, 0.0, 1.0],
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0],
        binormal: [0.0, 1.0, 0.0],
        water: [3.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.25, 0.75, 0.0],
        ..Default::default()
    };
    let surface = |tri| WaterSurface { method: "m".into(), surface: Surface { look: 0, page: 2, cluster: 4, vertices: vec![v(0.0), v(1.0), v(2.0)], triangles: vec![tri] } };
    // Forward is +y, left is -x, up is +z: a quarter turn about up.
    let turned = Placement {
        scale: 2.0,
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        position: [10.0, 20.0, 30.0],
        definition: 0,
        flags: 0,
        sphere: ([0.0; 3], 0.0),
        lightmap_texcoords: -1,
    };
    let mut out = [surface([0, 1, 2])];
    place(&mut out, &turned);
    let s = &out[0].surface;
    // (x, 0, 1) is x forward and 1 up: 2 * x along +y, 2 up.
    assert_eq!(s.vertices[1].position, [10.0, 22.0, 32.0]);
    assert_eq!(s.vertices[2].position, [10.0, 24.0, 32.0]);
    assert_eq!(s.vertices[0].normal, [0.0, 0.0, 1.0]);
    assert_eq!(s.vertices[0].tangent, [0.0, 1.0, 0.0], "x turns to forward");
    assert_eq!(s.vertices[0].binormal, [-1.0, 0.0, 0.0], "y turns to left");
    // The depth scales; the amplitude and the shape coordinates stay.
    assert_eq!(s.vertices[0].water, [3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.25, 0.75, 0.0]);
    assert_eq!((s.look, s.page, s.cluster, s.triangles.clone()), (0, 2, 4, vec![[0, 1, 2]]));
    // A mirrored basis (left flipped) reverses each triangle.
    let mirrored = Placement { basis: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], ..turned };
    let mut out = [surface([0, 1, 2])];
    place(&mut out, &mirrored);
    assert_eq!(out[0].surface.triangles, vec![[0, 2, 1]]);
}

/// `picks` with `category` set to `option`.
fn with(picks: &[(String, String)], category: &str, option: &str) -> Vec<(String, String)> {
    picks.iter().map(|(c, o)| if c == category { s(c, option) } else { (c.clone(), o.clone()) }).collect()
}

#[test]
fn paired_bumps_read_only_active_maps_and_require_authored_damping() {
    let (picks, mut floats, mut textures, mut animated) = riverworld();
    let picks = with(&with(&with(&with(&picks, "waveshape", "bump"), "watercolor", "pure"), "global_shape", "none"), "foam", "none");
    floats.retain(|(n, _)| !n.contains("wave") && !n.contains("slope") && !n.starts_with("choppiness") && !n.starts_with("displacement"));
    floats.extend([
        ("bump_map".into(), [0.09, 0.09, 0.0, 0.0]),
        ("bump_detail_map".into(), [0.07, 0.07, 0.0, 1.0]),
        ("water_color_pure".into(), [0.5; 4]),
    ]);
    textures.retain(|(n, ..)| n == "environment_map");
    textures.push(("bump_map".into(), Some("base".into()), 0));
    textures.push(("bump_detail_map".into(), Some("detail".into()), 0));
    assert!(build("w", &picks, &floats, &textures, &animated).unwrap_err().contains("wave_visual_damping_distance"));
    animated.push(Animated { parameter: "wave_visual_damping_distance".into(), kind: 0, period: 0.0, from: 500.0, to: 500.0 });
    animated.push(Animated { parameter: "bump_detail_map".into(), kind: 6, period: 40.0, from: 1.0, to: 0.0 });
    animated.reverse(); // stale array scroll comes after the detail normal
    let (l, paths, losses) = build("w", &picks, &floats, &textures, &animated).unwrap();
    assert!(losses.is_empty(), "{losses:?}");
    assert_eq!(paths.len(), 3);
    assert!(l.paired_normals());
    assert_eq!(l.params[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2], [0.0, -1.0 / 40.0]);
    assert_eq!(l.params[param::TIME_WARP_PERIOD], 0.0);
    assert_eq!(l.params[param::WAVE_HEIGHT..=param::WAVE_HEIGHT_AUX], [0.0; 2]);
    textures.last_mut().unwrap().1 = None;
    assert!(build("w", &picks, &floats, &textures, &animated).unwrap_err().contains("bump_detail_map"));
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_floodgate_bump_maps_are_two_independent_flat_textures() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "050_floodvoi").unwrap();
    let id = set.main.find_tag(r"levels\solo\050_floodvoi\shaders\voi_flood_small_water", FourCc::new(RMW).unwrap()).unwrap();
    let (l, paths, losses) = look(&mut set.main, id).unwrap();
    assert!(losses.is_empty(), "{losses:?}");
    assert!(l.paired_normals());
    assert_eq!(l.params[param::WAVE_VISUAL_DAMPING_DISTANCE], 500.0);
    assert_eq!(l.params[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4], [0.09, 0.09, 0.0, 0.0]);
    assert_eq!(l.params[param::SLOPE_XFORM..param::SLOPE_XFORM + 4], [0.07, 0.07, 0.0, 1.0]);
    assert_eq!(l.params[param::NORMAL_SCROLL..param::NORMAL_SCROLL + 2], [1.0 / 30.0, 1.0 / 30.0]);
    assert_eq!(l.params[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2], [1.0 / 30.0, -1.0 / 40.0]);
    assert_eq!(paths.len(), 3);
    let mut pages = Pages::default();
    for (slot, side) in [(map::DISPLACEMENT, 256), (map::SLOPE, 128)] {
        let (name, layout) = &paths[slot];
        assert_eq!(*layout, Layout::Flat);
        let (t, format, _) = crate::textures::texture(&mut set, &mut pages, name).unwrap();
        assert_eq!(format, Format::Ctx1);
        assert_eq!((t.key, t.width, t.height), (l.maps[slot].key, side, side));
    }
}

#[test]
fn painted_foam_keeps_both_textures_without_height_or_bank_constants() {
    let (picks, mut floats, textures, animated) = riverworld();
    let painted = with(&with(&picks, "foam", "paint"), "bankalpha", "none");
    floats.retain(|(n, _)| !matches!(n.as_str(), "foam_height" | "foam_pow" | "bankalpha_infuence_depth"));
    let (l, paths, losses) = build("painted", &painted, &floats, &textures, &animated).unwrap();
    assert!(losses.is_empty(), "{losses:?}");
    assert_eq!((l.options.foam, l.options.global_shape, l.options.bank_alpha), (2, 1, 0));
    assert_eq!(paths.len(), 7);
    for slot in [map::SHAPE, map::FOAM, map::FOAM_DETAIL] {
        assert_eq!(l.maps[slot].layout, Layout::Flat);
    }
    assert_eq!(&l.params[param::FOAM_XFORM..param::FOAM_XFORM + 4], &[2.0, 1.0, 0.0, 0.0]);
    assert_eq!(&l.params[param::FOAM_DETAIL_XFORM..param::FOAM_DETAIL_XFORM + 4], &[3.0, 1.5, 0.0, 0.0]);
    assert_eq!(l.params[param::FOAM_DETAIL_SCROLL + 1], 1.0 / 22.0);

    for option in ["auto", "both"] {
        let picks = with(&painted, "foam", option);
        assert!(build("w", &picks, &floats, &textures, &animated).unwrap_err().contains("foam_height"));
    }
    let depth = with(&painted, "bankalpha", "depth");
    assert!(build("w", &depth, &floats, &textures, &animated).unwrap_err().contains("bankalpha_infuence_depth"));
    for name in ["global_shape_texture", "foam_texture", "foam_texture_detail"] {
        let short: Vec<_> = textures.iter().filter(|(n, ..)| n != name).cloned().collect();
        assert!(build("w", &painted, &floats, &short, &animated).unwrap_err().contains(name));
    }
}

/// Sierra's rivers and dam paint foam in the blue channel of their shape
/// maps. The dam and the base pool have no bank attenuation.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_campaign_water_respects_painted_foam_and_disabled_bank_alpha() {
    let Some(path) = crate::tests::iso_path() else { return };
    let group = FourCc::new(RMW).unwrap();
    for (stem, count) in [("010_jungle", 10), ("020_base", 3), ("100_citadel", 3)] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let m = &mut set.main;
        let methods = m.tags_of_group(group);
        assert_eq!(methods.len(), count, "{stem}");
        for id in methods {
            let (l, _, _) = look(m, id).unwrap_or_else(|e| panic!("{stem} {id:?}: {e}"));
            let name = l.name.rsplit('\\').next().unwrap();
            if name == "hb_water_010" {
                assert_eq!((l.options.foam, l.options.bank_alpha), (1, 0));
                assert_eq!(l.params[param::FOAM_POW], 2.0);
            }
            let (shape, scale, bank) = match name {
                "water_river_010" => ("water_010_river_shape", 3.0, 1),
                "water_river_060" => ("water_060_river_shape", 5.0, 1),
                "water_dam" => ("water_050_river_shape", 2.0, 0),
                _ => continue,
            };
            assert_eq!((l.options.foam, l.options.global_shape, l.options.bank_alpha), (2, 1, bank), "{name}");
            assert_eq!(l.maps[map::SHAPE].key, map_key(&format!(r"levels\solo\010_jungle\bitmaps\water\{shape}")));
            assert_eq!(l.params[param::FOAM_XFORM], scale, "{name}");
            assert_eq!(l.maps[map::FOAM].layout, Layout::Flat);
            assert_eq!(l.maps[map::FOAM_DETAIL].layout, Layout::Flat);
        }
    }
}

/// Verify both ends of the river conversion. Looking up the method alone
/// cannot catch a dropped BSP surface or an unreadable painted shape map.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_sierra_river_surfaces_round_trip_with_their_painted_maps() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "010_jungle").unwrap();
    let names = crate::structure::bsp_names(&mut set).unwrap();
    let mut pages = Pages::default();
    let mut decoded = std::collections::BTreeSet::new();
    for (bsp, river) in [("010", "010"), ("030", "060"), ("040", "060"), ("050", "060"), ("060", "060")] {
        let suffix = format!(r"\010_bsp_{bsp}");
        let index = names.iter().position(|name| name.ends_with(&suffix)).unwrap();
        let c = crate::structure::convert(&mut set, index, "halo3\\").unwrap();
        let method = format!(r"levels\solo\010_jungle\shaders\water\water_river_{river}");
        assert!(c.water.iter().any(|w| w.method == method && !w.surface.triangles.is_empty()), "{suffix}: no {method}");
        let (packed, losses) = pack(&mut set.main, c.checksum, &c.water);
        let back = wp::Pack::parse(&packed.to_bytes().unwrap()).unwrap();
        assert_eq!(back.structure_checksum, c.checksum);
        assert_eq!(back.surfaces.len(), c.water.len(), "{suffix}: {losses:?}");
        for (source, surface) in c.water.iter().zip(&back.surfaces) {
            let look = &back.looks[usize::from(surface.look)];
            assert_eq!(look.name, source.method, "{suffix}");
            assert_eq!(surface.triangles, source.surface.triangles);
            assert_eq!(surface.vertices, source.surface.vertices);
        }
        let look = back.looks.iter().find(|l| l.name == method).unwrap();
        assert_eq!((look.options.global_shape, look.options.foam), (1, 2));
        let shape = format!(r"levels\solo\010_jungle\bitmaps\water\water_{river}_river_shape");
        let foam = r"levels\shared\bitmaps\nature\water\wave_foam";
        for (slot, name) in [(map::SHAPE, shape.as_str()), (map::FOAM, foam), (map::FOAM_DETAIL, foam)] {
            let binding = look.maps[slot];
            assert_eq!((binding.layout, binding.key), (Layout::Flat, map_key(name)), "{suffix}: {name}");
            if decoded.insert(binding.key) {
                let (texture, _, _) = crate::textures::texture(&mut set, &mut pages, name).unwrap();
                assert_eq!(texture.key, binding.key);
                assert!(!texture.levels.is_empty(), "{name}");
            }
        }
    }
}

/// `watercolor=pure` reads `water_color_pure` and no coefficient;
/// `bankalpha=paint` reads no influence depth but keeps the colour map,
/// for its alpha (the `shaders\water` options' `rmop` parameters:
/// Zanzibar's `zanzibar_water_awesome`).
#[test]
fn pure_water_colour_and_a_painted_bank_read_their_own_values() {
    let (picks, mut floats, textures, animated) = riverworld();
    // Zanzibar's: pure colour, painted bank, depth-shaped; its template
    // gives no coefficient or influence depth.
    let zan = with(&with(&with(&picks, "watercolor", "pure"), "bankalpha", "paint"), "global_shape", "depth");
    floats.retain(|(n, _)| n != "watercolor_coefficient" && n != "bankalpha_infuence_depth");
    floats.push(("water_color_pure".into(), [0.1, 0.4, 0.5, 1.0]));
    floats.push(("globalshape_infuence_depth".into(), [2.0; 4]));
    let (l, paths, _) = build("zanzibar_water_awesome", &zan, &floats, &textures, &animated).unwrap();
    assert_eq!(l.options, Options { global_shape: 2, foam: 3, reflection: 1, refraction: 1, bank_alpha: 2, watercolor: 0, no_dynamic_lights: false, cube_reflection: false });
    assert_eq!(l.params[param::WATER_COLOR_PURE..param::WATER_COLOR_PURE + 3], [0.1, 0.4, 0.5]);
    assert_eq!(l.params[param::WATERCOLOR_COEFFICIENT], 1.0);
    assert_eq!(l.params[param::BANKALPHA_INFLUENCE_DEPTH], 0.0);
    // The colour map stays: it holds the painted bank.
    assert_eq!(l.maps[map::WATERCOLOR].layout, Layout::Flat);
    assert!(paths.iter().any(|(p, _)| p.ends_with("riverworld_water_diffuse")));
    // Depth controls the waves, but painted foam still samples blue.
    assert_eq!(l.maps[map::SHAPE].layout, Layout::Flat);
    let without_shape: Vec<_> = textures.iter().filter(|(n, ..)| n != "global_shape_texture").cloned().collect();
    assert!(build("w", &zan, &floats, &without_shape, &animated).unwrap_err().contains("global_shape_texture"));
    let automatic = with(&zan, "foam", "auto");
    let (l, _, _) = build("w", &automatic, &floats, &without_shape, &animated).unwrap();
    assert_eq!(l.maps[map::SHAPE].layout, Layout::None);
    // Pure colour with a depth bank draws no colour map at all.
    let flat = with(&zan, "bankalpha", "depth");
    floats.push(("bankalpha_infuence_depth".into(), [0.3; 4]));
    let (l, paths, _) = build("w", &flat, &floats, &textures, &animated).unwrap();
    assert_eq!((l.options.watercolor, l.options.bank_alpha), (0, 1));
    assert_eq!(l.maps[map::WATERCOLOR].layout, Layout::None);
    assert_eq!(paths.len(), 6, "two arrays, a cube, the painted foam mask and two foam maps");
    assert_eq!(l.params[param::BANKALPHA_INFLUENCE_DEPTH], 0.3);
    // A pure colour the template does not give refuses the look.
    floats.retain(|(n, _)| n != "water_color_pure");
    assert!(build("w", &flat, &floats, &textures, &animated).unwrap_err().contains("water_color_pure"));
}

/// Deadlock's and Zanzibar's water read into looks: the painted bank on
/// both, the pure colour on Zanzibar's.
///
/// ```sh
/// H3_ISO=disc/halo3.iso cargo xtask test -p h3_convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_deadlock_s_and_zanzibar_s_water_convert() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    for (stem, pure) in [("deadlock", false), ("zanzibar", true)] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let m = &mut set.main;
        let id = m
            .tags_of_group(FourCc::new(RMW).unwrap())
            .into_iter()
            .find(|&id| m.tag_name(id).is_some_and(|n| n.ends_with("_water_awesome")))
            .unwrap_or_else(|| panic!("no water on {stem}"));
        let (l, paths, losses) = look(m, id).unwrap_or_else(|e| panic!("{stem}: {e}"));
        eprintln!("{stem}: {:?} {} maps, {losses:?}", l.options, paths.len());
        assert_eq!(l.options.bank_alpha, 2, "{stem}: the bank is painted");
        assert_eq!(l.options.watercolor, if pure { 0 } else { 1 }, "{stem}: colour");
        assert_ne!(l.maps[map::WATERCOLOR].layout, Layout::None, "{stem}: the colour map holds the bank");
        let colour = &l.params[param::WATER_COLOR_PURE..param::WATER_COLOR_PURE + 3];
        assert_eq!(colour.iter().any(|&v| v != 0.0), pure, "{stem}: pure colour");
        assert_eq!((l.options.global_shape, l.options.foam), (2, 3));
        let shape = format!(r"levels\multi\{stem}\bitmaps\{stem}_water_awesome_chop");
        assert!(paths.contains(&(shape.clone(), Layout::Flat)), "{stem}: {paths:?}");
        let binding = l.maps[map::SHAPE];
        assert_eq!((binding.layout, binding.key), (Layout::Flat, map_key(&shape)));
        let (texture, _, _) = crate::textures::texture(&mut set, &mut Pages::default(), &shape).unwrap();
        assert_eq!(texture.key, binding.key);
        assert!(!texture.levels.is_empty());
    }
}

/// The `rmw ` picks of the eleven multiplayer maps, read off the disc
/// (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md): only
/// Valhalla, Deadlock and Zanzibar hold water, one `rmw ` each, and every
/// pick of those three is in [`ACCEPTED`]; no other pick is in use.
#[test]
fn every_pick_the_multiplayer_maps_use_is_accepted() {
    // In `ACCEPTED`'s category order: waveshape, watercolor, reflection,
    // refraction, bankalpha, appearance, global_shape, foam.
    let maps: [(&str, [&str; 8]); 3] = [
        ("riverworld", ["default", "texture", "static", "dynamic", "depth", "default", "paint", "both"]),
        ("deadlock", ["default", "texture", "static", "dynamic", "paint", "default", "depth", "both"]),
        ("zanzibar", ["default", "pure", "static", "dynamic", "paint", "default", "depth", "both"]),
    ];
    for (stem, options) in maps {
        for ((category, allowed), option) in ACCEPTED.iter().zip(options) {
            assert!(allowed.contains(&option), "{stem}: {category}={option} is not accepted");
        }
    }
    assert_eq!(ACCEPTED.len(), 8, "a category no multiplayer map uses was added");
}

/// Every `rmw ` of the eleven multiplayer maps reads into a look: none
/// refuses a pick.
///
/// ```sh
/// H3_ISO=disc/halo3.iso cargo xtask test -p h3_convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_multiplayer_map_s_water_reads() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut seen = 0;
    for stem in [
        "riverworld", "deadlock", "zanzibar", "chill", "construct", "cyberdyne", "guardian", "isolation", "salvation", "shrine", "snowbound",
    ] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let m = &mut set.main;
        for id in m.tags_of_group(FourCc::new(RMW).unwrap()) {
            look(m, id).unwrap_or_else(|e| panic!("{stem}: {e}"));
            seen += 1;
        }
    }
    assert_eq!(seen, 3, "Valhalla, Deadlock and Zanzibar hold the only `rmw ` tags");
}

/// An underwater setting keeps its name and murkiness; a short colour
/// reads zero past its values.
#[test]
fn an_underwater_setting_keeps_its_fields() {
    let u = underwater_entry("water_physics03", 1.0, &[0.345, 0.58, 0.596]);
    assert_eq!((u.name.as_str(), u.murkiness, u.fog_color), ("water_physics03", 1.0, [0.345, 0.58, 0.596]));
    assert_eq!(underwater_entry("x", 2.0, &[0.5]).fog_color, [0.5, 0.0, 0.0]);
}

/// A volume of water goes to the setting of its name; one the sky has none
/// for gets one with no fog.
#[test]
fn a_volume_goes_to_the_setting_of_its_name() {
    let mut settings = vec![underwater_entry("water_physics0", 1.0, &[0.1, 0.2, 0.3])];
    let volume = |x: f32| Volume { planes: vec![[1.0, 0.0, 0.0, x]], flow: [0.0; 3] };
    in_settings(&mut settings, vec![("Water_Physics0".into(), volume(1.0)), ("river".into(), volume(2.0)), ("river".into(), volume(3.0))]);
    assert_eq!(settings.len(), 2);
    assert_eq!(settings[0].volumes, [volume(1.0)]);
    assert_eq!((settings[1].name.as_str(), settings[1].murkiness), ("river", 0.0));
    assert_eq!(settings[1].volumes, [volume(2.0), volume(3.0)]);
}

/// A flow is a direction, half a unit a second on the level and faster down
/// a slope; still water has none.
#[test]
fn a_flow_runs_as_fast_as_halo_3_runs_it() {
    assert_eq!(velocity([0.0; 3], 0.0), [0.0; 3]);
    assert_eq!(velocity([0.0, -1.0, 0.0], 0.0), [0.0, -0.5, 0.0]);
    let down = velocity([1.0, 0.0, 0.0], std::f32::consts::FRAC_PI_4)[0];
    assert!((down - 2.0).abs() < 1e-5, "{down}");
}

/// The volumes of water of Last Resort and Valhalla, off the disc: one box
/// of six planes on the beach, flowing; fourteen on Valhalla, the sea's two
/// still.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_water_volumes_read() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    for (stem, count, still) in [("zanzibar", 1, 0), ("riverworld", 14, 2)] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let v = volumes(&mut set.main).unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert_eq!(v.len(), count, "{stem}");
        assert_eq!(v.iter().filter(|(_, v)| v.flow == [0.0; 3]).count(), still, "{stem}");
        assert!(v.iter().all(|(name, v)| name.starts_with("water_physics") && v.planes.len() >= 6), "{stem}");
    }
}

/// The underwater settings of the maps, off the disc
/// (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md):
/// Valhalla 14 of murkiness 1, Deadlock and Zanzibar one each; the others
/// none.
///
/// ```sh
/// H3_ISO=disc/halo3.iso cargo xtask test -p h3_convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_underwater_settings_read() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    for (stem, count) in [("riverworld", 14), ("deadlock", 1), ("zanzibar", 1), ("chill", 0), ("guardian", 0)] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let u = underwater_settings(&mut set.main).unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert_eq!(u.len(), count, "{stem}");
        assert!(u.iter().all(|e| e.murkiness == 1.0 && e.name.starts_with("water_physics")), "{stem}: {u:?}");
    }
}

/// A `rwrd` tag's bytes as `read_tag` returns them: the 0x4c-byte root
/// (a big-endian flags word, then eight floats), then whatever follows up
/// to the next tag (sweetener blocks, the next `rwrd`). Only the root's
/// floats are the definition's.
#[test]
fn a_ripple_definition_reads_its_word_and_its_one_entry() {
    let large = [0.2f32, 0.06, 1.0, 1.0, 0.1, 2.0, 0.5, 0.1];
    // The tail is the disc's default_large's: a count, a float and sound
    // references, whose bytes are not finite floats at the old stride.
    let mut bytes = vec![0xffu8; 0xdc];
    bytes[..4].copy_from_slice(&1u32.to_be_bytes());
    for (i, f) in large.iter().enumerate() {
        bytes[4 + i * 4..8 + i * 4].copy_from_slice(&f.to_be_bytes());
    }
    let d = ripple_definition("fx\\water\\default_large", &bytes).unwrap();
    assert_eq!((d.header, d.entries), (1, vec![large]));
    // A tag short of the word and eight floats is refused; the root alone is enough.
    assert!(ripple_definition("x", &bytes[..4 + 31]).is_err());
    assert!(ripple_definition("x", &bytes[..2]).is_err());
    assert_eq!(ripple_definition("x", &bytes[..0x4c]).unwrap().entries.len(), 1);
    // A value that is not finite refuses that definition, never the pack.
    let mut bad = bytes.clone();
    bad[4..8].copy_from_slice(&f32::NAN.to_be_bytes());
    assert!(ripple_definition("x", &bad).is_err());
}

/// The ripples of the three maps that hold water, off the disc
/// (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md): every
/// liquid material's three sizes read, with no loss, and the default
/// definitions hold the values their own tags hold (each tag is its own
/// root; `default_small`, `_medium` and `_large` are neighbours in the map,
/// which an earlier reader took for one tag of three entries).
///
/// ```sh
/// H3_ISO=disc/halo3.iso cargo xtask test --no-ledger -p h3_convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_ripples_of_the_water_maps_read() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    for stem in ["riverworld", "deadlock", "zanzibar"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let (r, lost) = ripples(&mut set.main).unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert!(lost.is_empty(), "{stem}: {lost:?}");
        assert!(!r.materials.is_empty() && r.materials.iter().all(|m| m.sizes.iter().all(Option::is_some)), "{stem}: {:?}", r.materials);
        let by = |n: &str| r.definitions.iter().find(|d| d.name == n).unwrap_or_else(|| panic!("{stem}: no {n}"));
        assert_eq!(by("fx\\water\\default_small").entries, vec![[0.05, 0.01, 0.3, 1.0, 0.01, 0.2, 0.1, 0.1]], "{stem}");
        assert_eq!(by("fx\\water\\default_medium").entries, vec![[0.15, 0.06, 0.6, 1.0, 0.15, 1.3, 0.4, 0.1]], "{stem}");
        assert_eq!(by("fx\\water\\default_large").entries, vec![[0.2, 0.06, 1.0, 1.0, 0.1, 2.0, 0.5, 0.1]], "{stem}");
        assert!(r.definitions.iter().all(|d| d.entries.len() == 1 && d.entries[0].iter().all(|f| f.is_finite())), "{stem}");
    }
}
