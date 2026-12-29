use h3_convert::water::{self as convert, ACCEPTED, Animated, RMW, ripple_definition};
use h3_map::FourCc;
use level_packs::texture_pack::{Curve, Format, Pack, Texture, path_for};
use level_packs::water_pack::{Layout, map, param};

use super::*;
use crate::looks::{ALL, HIGH_GROUND, LAST_RESORT, VALHALLA};

/// What the converter makes of a tag that says what `look` says.
fn converted(look: &Settings) -> Look {
    let wide = |values: &[f32]| std::array::from_fn(|i| values.get(i).copied().unwrap_or(0.0));
    let (values, waves, foam) = (&look.values, &look.values.waves, &look.values.foam);
    let floats: Vec<(String, [f32; 4])> = [
        ("slope_range_x", &waves.slope_range[..1]),
        ("slope_range_y", &waves.slope_range[1..]),
        ("wave_displacement_array", &waves.displacement[..]),
        ("wave_slope_array", &waves.slope[..]),
        ("detail_slope_scale_x", &waves.detail_slope_scale[..1]),
        ("detail_slope_scale_y", &waves.detail_slope_scale[1..2]),
        ("detail_slope_scale_z", &waves.detail_slope_scale[2..]),
        ("detail_slope_steepness", &[waves.detail_slope_steepness][..]),
        ("displacement_range_x", &waves.displacement_range[..1]),
        ("displacement_range_y", &waves.displacement_range[1..2]),
        ("displacement_range_z", &waves.displacement_range[2..]),
        ("wave_height", &[waves.height][..]),
        ("wave_height_aux", &[waves.height_aux][..]),
        ("choppiness_forward", &waves.choppiness[..1]),
        ("choppiness_backward", &waves.choppiness[1..2]),
        ("choppiness_side", &waves.choppiness[2..]),
        ("wave_visual_damping_distance", &[waves.visual_damping_distance][..]),
        ("minimal_wave_disturbance", &[waves.minimal_disturbance][..]),
        ("globalshape_infuence_depth", &[values.global_shape_influence_depth][..]),
        ("watercolor_coefficient", &[values.watercolor_coefficient][..]),
        ("water_color_pure", &values.water_color_pure[..]),
        ("bankalpha_infuence_depth", &[values.bankalpha_influence_depth][..]),
        ("reflection_coefficient", &[values.reflection_coefficient][..]),
        ("sunspot_cut", &[values.sunspot_cut][..]),
        ("shadow_intensity_mark", &[values.shadow_intensity_mark][..]),
        ("refraction_texcoord_shift", &[values.refraction_texcoord_shift][..]),
        ("water_murkiness", &[values.murkiness][..]),
        ("refraction_extinct_distance", &[values.refraction_extinct_distance][..]),
        ("refraction_depth_dominant_ratio", &[values.refraction_depth_dominant_ratio][..]),
        ("fresnel_coefficient", &[values.fresnel_coefficient][..]),
        ("water_diffuse", &values.water_diffuse[..]),
        ("foam_texture", &foam.texture[..]),
        ("foam_texture_detail", &foam.detail[..]),
        ("foam_height", &[foam.height][..]),
        ("foam_pow", &[foam.pow][..]),
    ]
    .into_iter()
    .map(|(name, values)| (name.to_owned(), wide(values)))
    .collect();
    let maps = &look.maps;
    let textures: Vec<(String, Option<String>, i64)> = [
        ("wave_displacement_array", maps.displacement, Wrap::Wrap),
        ("wave_slope_array", maps.slope, Wrap::Wrap),
        ("global_shape_texture", maps.shape.0, maps.shape.1),
        ("watercolor_texture", maps.watercolor.0, maps.watercolor.1),
        ("environment_map", maps.environment, Wrap::Clamp),
        ("foam_texture", maps.foam, Wrap::Wrap),
        ("foam_texture_detail", maps.foam_detail, Wrap::Wrap),
    ]
    .into_iter()
    .map(|(name, path, wrap)| (name.to_owned(), Some(path.to_owned()), i64::from(wrap == Wrap::Clamp)))
    .collect();
    let moving = |parameter: &str, kind: i64, period: f32, to: f32| Animated { parameter: parameter.to_owned(), kind, period, from: 0.0, to };
    let animated = [
        moving("time_warp", 0, waves.period, 1.0),
        moving("time_warp_aux", 0, waves.period_aux, 1.0),
        moving("wave_slope_array", 5, 1.0, waves.slope_scroll[0]),
        moving("wave_slope_array", 6, 1.0, waves.slope_scroll[1]),
        moving("foam_texture", 5, 1.0, foam.scroll[0]),
        moving("foam_texture", 6, 1.0, foam.scroll[1]),
        moving("foam_texture_detail", 5, 1.0, foam.detail_scroll[0]),
        moving("foam_texture_detail", 6, 1.0, foam.detail_scroll[1]),
    ];
    let picks: Vec<(String, String)> = look.picks.rows().iter().map(|(c, o)| ((*c).to_owned(), (*o).to_owned())).collect();
    let (made, _, lost) = convert::build(look.method, &picks, &floats, &textures, &animated).expect("a look the converter takes");
    assert!(lost.is_empty(), "{}: {lost:?}", look.name);
    made
}

/// Every value lands where the converter puts the same one, and each pick
/// and map is bound as it binds them.
#[test]
fn each_water_is_what_the_converter_makes_of_its_tag() {
    for look in ALL {
        assert_eq!(look.look(), converted(look), "{}", look.name);
    }
}

#[test]
fn every_pick_is_one_the_shader_was_decoded_for() {
    for look in ALL {
        for (category, pick) in look.picks.rows() {
            let (_, taken) = ACCEPTED.iter().find(|(c, _)| *c == category).expect("a category");
            assert!(taken.contains(&pick), "{}: {category}={pick}", look.name);
        }
    }
}

/// The values docs/games/h3/notes/2026-12-06-water-shader-evidence.md and
/// docs/games/h3/notes/2026-12-29-water-settings.md give, by the pack's own
/// places for them.
#[test]
fn the_values_are_the_evidence_notes() {
    let of = |look: &Settings, at: usize, n: usize| look.look().params[at..at + n].to_vec();
    assert_eq!(of(&VALHALLA, param::REFLECTION_COEFFICIENT, 1), [600.0]);
    assert_eq!(of(&VALHALLA, param::DETAIL_SLOPE_SCALE, 4), [10.0, 3.0, 3.0, 0.5]);
    assert_eq!(of(&VALHALLA, param::WATER_MURKINESS, 2), [3.0, 1000.0]);
    assert_eq!(of(&VALHALLA, param::TIME_WARP_PERIOD, 2), [0.8, 1.2]);
    assert_eq!(of(&LAST_RESORT, param::DISPLACEMENT_XFORM, 4), [2.31, 1.78, 0.0, 0.0]);
    assert_eq!(of(&LAST_RESORT, param::REFLECTION_COEFFICIENT, 1), [15.0]);
    assert_eq!(of(&LAST_RESORT, param::WATER_MURKINESS, 2), [200.0, 120.0]);
    assert_eq!(of(&LAST_RESORT, param::WATER_COLOR_PURE, 3), [0.035_294_12, 0.133_333_34, 0.129_411_77]);
    assert_eq!(of(&HIGH_GROUND, param::CHOPPINESS, 3), [5.0, 3.0, 3.0]);
    assert_eq!(of(&HIGH_GROUND, param::FOAM_XFORM, 4), [5.0, 4.0, 1.0, 1.0]);
    assert_eq!(of(&HIGH_GROUND, param::TIME_WARP_PERIOD, 2), [1.537, 1.137]);
    assert_eq!([&LAST_RESORT, &VALHALLA, &HIGH_GROUND].map(|l| l.amplitude), [3.811_503_9, 3.177_561_3, 2.515_930_2]);
}

/// Without a Halo 3 the settings are the same, every map is there, and each
/// that was made is named.
#[test]
fn with_no_halo_3_the_maps_are_made_and_said() {
    let mut pictures = Pictures::none();
    let placed = LAST_RESORT.placed(1000, &mut pictures);
    assert_eq!(placed.look.options, LAST_RESORT.picks.options());
    for (slot, bound) in placed.look.maps.iter().enumerate().filter(|(_, m)| m.layout != Layout::None) {
        assert_eq!(bound.key, 1000 + slot as u64);
        assert_eq!(placed.textures.iter().filter(|t| t.key == bound.key).count(), 1, "slot {slot}");
    }
    assert_eq!(pictures.made(), ["ripples on the waves", "reflected sky", "foam"]);
    let why = pictures.why().expect("a reason");
    assert!(why.contains("Last Resort") && why.contains("foam"), "{why}");
    ripple::shapes(7, &mut pictures);
    assert_eq!(pictures.made().last(), Some(&"splash rings"));
}

/// The waves are the same for a player with Halo 3, one without and a
/// simulation that draws nothing.
#[test]
fn everyone_has_the_same_waves() {
    let root = std::env::temp_dir().join(format!("h3-water-waves-{}", std::process::id()));
    let own = Texture {
        key: h3_tags::shader::map_key(LAST_RESORT.maps.displacement),
        width: 2,
        height: 6,
        format: Format::Rgba8,
        curve: Curve::Linear,
        levels: vec![vec![9; 48]],
    };
    Pack { structure_checksum: 1, textures: vec![own] }.write(&path_for(&root, LAST_RESORT.level, 0)).expect("a pack");
    let waves = |mut pictures: Pictures| LAST_RESORT.placed(1000, &mut pictures).textures.into_iter().find(|t| t.key == 1000 + map::DISPLACEMENT as u64).expect("waves");
    let with = waves(Pictures::imported(&root));
    std::fs::remove_dir_all(&root).expect("removed");
    assert_eq!(with, waves(Pictures::none()));
    assert_eq!(with, waves(Pictures::waves()));
    assert!(with.width > 2);
}

/// The waves keep their height and their length in the world.
#[test]
fn a_placed_water_has_the_size_its_own_level_gives_it() {
    for look in ALL {
        let placed = look.placed(0, &mut Pictures::none());
        let at = |params: &[f32; param::COUNT]| (params[param::DISPLACEMENT_XFORM] * params[param::DISPLACEMENT_XFORM + 1]).sqrt();
        let (own, here) = (at(&look.look().params), at(&placed.look.params));
        assert!((look.amplitude / own - placed.water[0] / here).abs() < 1e-4, "{}: height", look.name);
        assert!((look.amplitude / own - 1.0 / (here * UV_PER_UNIT)).abs() < 1e-4, "{}: length", look.name);
        assert!(placed.water[1] > look.values.global_shape_influence_depth);
    }
    assert!((LAST_RESORT.height() - 0.263_15).abs() < 1e-4, "{}", LAST_RESORT.height());
}

/// A map the player imported is used as it is stored; one with another shape
/// is not, and is said.
#[test]
fn an_imported_picture_is_used_under_the_reserved_key() {
    let root = std::env::temp_dir().join(format!("h3-water-{}", std::process::id()));
    let texture = |path: &str, width: u32, height: u32| Texture {
        key: h3_tags::shader::map_key(path),
        width,
        height,
        format: Format::Rgba8,
        curve: Curve::Gamma2,
        levels: vec![vec![9; (width * height * 4) as usize]],
    };
    let maps = &LAST_RESORT.maps;
    let textures = vec![texture(maps.environment, 2, 12), texture(maps.foam, 4, 4), texture(maps.slope, 4, 4), texture(ripple::PATTERN, 2, 6)];
    Pack { structure_checksum: 1, textures }.write(&path_for(&root, LAST_RESORT.level, 0)).expect("a pack");
    let mut pictures = Pictures::imported(&root);
    let placed = LAST_RESORT.placed(1000, &mut pictures);
    let shapes = ripple::shapes(7, &mut pictures);
    std::fs::remove_dir_all(&root).expect("removed");
    let cube = placed.textures.iter().find(|t| t.key == 1000 + map::ENVIRONMENT as u64).expect("a cube");
    assert_eq!((cube.width, cube.height, cube.curve, cube.levels[0][0]), (2, 12, Curve::Gamma2, 9));
    assert_eq!((shapes.width, &shapes.levels[0][..4]), (2, &[9, 9, 9, 0][..]));
    assert_eq!(pictures.made(), ["ripples on the waves"], "a flat map is no array of slopes");
    assert!(pictures.why().expect("a reason").contains("4x4"));
}

/// The engine's sums, by hand: a tenth of a unit is drawn at 1, a life is a
/// third of the way up its range, and the large one widens at the cap.
#[test]
fn a_ripple_is_made_as_halo_3_s_engine_makes_it() {
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} is not {b}");
    let [small, medium, large] = &ripple::RIPPLES;
    for (ripple, strength, seconds, widens) in [(small, 0.1, 0.13333, 1.8), (medium, 0.6, 0.7, 3.8), (large, 0.6, 1.0, 5.54545)] {
        let made = ripple::made(&ripple.entry()).expect("a ripple");
        near(made.strength, strength);
        near(made.seconds, seconds);
        near(made.widens, widens);
    }
    assert_eq!(ripple::made(&[0.0, 0.1, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]), None, "it has no radius");
}

/// The pack reads three floats short of what the crate has of a ripple, so
/// what both have is held against the converter's reading of the bytes.
#[test]
fn the_ripples_are_what_the_converter_reads() {
    let packed = ripple::packed(5);
    for (ripple, packed) in ripple::RIPPLES.iter().zip(&packed.definitions) {
        assert_eq!(ripple.bytes().len(), 0x4c);
        assert_eq!(&ripple_definition(ripple.name, &ripple.bytes()).expect("a definition"), packed);
    }
    assert_eq!(packed.materials.len(), 5);
    assert!(packed.materials.iter().all(|m| m.sizes == [Some(0), Some(1), Some(2)]));
    assert_eq!((packed.pattern.key, packed.pattern.layout), (5, Layout::Array));
}

/// The crate is numbers and names: nothing in it is a picture's bytes.
#[test]
fn no_picture_is_in_the_crate() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            assert!(name == "BUCK" || name.ends_with(".rs") || name.ends_with(".toml"), "{name}");
            let text = std::fs::read_to_string(&path).expect("text");
            assert!(!text.contains(concat!("include_", "bytes!")), "{name}");
        }
    }
}

fn disc() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("H3_ISO") {
        return Some(path.into());
    }
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    ["../../../disc/halo3.iso", "../../../../../../disc/halo3.iso"].map(|p| here.join(p)).into_iter().find(|p| p.exists())
}

/// Every number, pick and map against the player's own disc, with the ripples
/// byte for byte and the liquids that name them.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_value_is_the_tag_s() {
    let Some(path) = disc() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    for look in ALL {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), look.level).expect("the level");
        let m = &mut set.main;
        let methods = m.tags_of_group(FourCc::new(RMW).expect("a group"));
        let id = methods.into_iter().find(|&id| m.tag_name(id) == Some(look.method)).unwrap_or_else(|| panic!("{}: no {}", look.level, look.method));
        let (on_disc, _, _) = convert::look(m, id).expect("a look");
        assert_eq!(look.look(), on_disc, "{}", look.name);

        let (on_disc, lost) = convert::ripples(m).expect("ripples");
        assert!(lost.is_empty(), "{lost:?}");
        let ours = ripple::packed(on_disc.pattern.key);
        assert_eq!(on_disc.pattern.key, h3_tags::shader::map_key(ripple::PATTERN));
        let named = |r: &water_pack::Ripples| -> Vec<(String, Vec<Option<String>>)> {
            let of = |at: &Option<u16>| at.and_then(|i| r.definitions.get(usize::from(i))).map(|d| d.name.clone());
            let mut all: Vec<_> = r.materials.iter().map(|m| (m.name.clone(), m.sizes.iter().map(of).collect())).collect();
            all.sort();
            all
        };
        assert_eq!(named(&ours), named(&on_disc), "{}", look.name);
        for ripple in &ripple::RIPPLES {
            let id = m.find_tag(ripple.name, FourCc::new("rwrd").expect("a group")).unwrap_or_else(|| panic!("no {}", ripple.name));
            let bytes = m.read_tag(id).expect("its bytes");
            assert_eq!(bytes[..0x4c], ripple.bytes(), "{} on {}", ripple.name, look.name);
        }
    }
}
