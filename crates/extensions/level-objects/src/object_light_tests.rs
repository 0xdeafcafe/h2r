use super::*;

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

/// The function that goes evenly from `low` at 0 to `high` at 1.
fn ramp(low: f32, high: f32) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x14];
    bytes[4..8].copy_from_slice(&low.to_le_bytes());
    bytes[8..12].copy_from_slice(&high.to_le_bytes());
    bytes
}

/// The second variable of retail's `globals\global_lighting_default`, for
/// everything but bipeds and creatures. Its ambient and shadow curves are
/// made straight.
fn retail() -> Variable {
    let function = |low, high| Some(Function::parse(&ramp(low, high)).unwrap());
    Variable {
        kinds: 0x1ffc,
        offset: 0.0,
        primary: [[0.0; 3], [1.0; 3]],
        from_up: 0.0,
        primary_by: function(0.57, 0.62),
        secondary: [[0.0; 3], [1.0; 3]],
        floor: [[0.25; 3], [0.75; 3]],
        turned: 5.0,
        secondary_by: function(0.55, 0.5),
        ambient: [[0.06; 3], [1.0; 3]],
        ambient_by: function(1.0, 0.3),
        shadow_by: function(0.0, 0.6),
    }
}

/// On a floor in the shade an object keeps the light around it that the
/// tag's least gives it, and its shadow is faint.
#[test]
fn a_vehicle_in_the_shade_is_lit_by_the_maps_own_tag() {
    let rules = LightRules { variables: vec![retail()], halo1: false };
    let floor = FloorTexels { page: [0.02; 3], base: [0.1, 0.5, 1.0], way: [0.0, 0.0, 0.5] };
    let HostLight { light, cast } = rules.over(&floor, 1);
    let around = 0.06 * (1.0 - 0.7 * 0.02) * 0.35 * 1.4;
    assert!(near(light.ambient, [around; 3]), "{light:?}");
    assert!(near(light.primary, [0.02 * 0.595; 3]), "{light:?}");
    assert!(near(light.primary_direction, [0.0, 0.0, -1.0]), "{light:?}");
    assert!(near(light.secondary, [0.0175, 0.02, 0.0225].map(|c| c * 0.525)), "{light:?}");
    let cast = cast.unwrap();
    assert!(near(cast.direction, [0.0, 0.0, -1.0]), "{cast:?}");
    assert!((cast.strength - 0.6 * 0.04).abs() < 1e-5, "{cast:?}");

    let without = LightRules::default().over(&floor, 1).light;
    assert!(light.ambient[0] > 2.0 * without.ambient[0], "{without:?}");
}

/// Light from the side draws no shadow longer than the tag's rule lets it.
#[test]
fn a_shadow_never_falls_flat() {
    let rules = LightRules { variables: vec![retail()], halo1: false };
    let floor = FloorTexels { page: [1.0; 3], base: [0.5; 3], way: [0.6, 0.0, 0.0] };
    let cast = rules.over(&floor, 1).cast.unwrap();
    assert!(near(cast.direction, [-0.8, 0.0, -0.6]), "{cast:?}");
    assert!((cast.strength - 0.6).abs() < 1e-5, "{cast:?}");
}

/// The last variable that names an object's kind lights it. A kind none
/// names is lit by the built-in rule.
#[test]
fn the_last_variable_of_a_kind_lights_it() {
    let marked = |kinds, least| Variable { kinds, ambient: [[least; 3], [1.0; 3]], ..retail() };
    let floor = FloorTexels { page: [0.0; 3], base: [0.5; 3], way: [0.0, 0.0, 1.0] };
    let share = 0.3 * 1.4;
    let ambient = |rules: &LightRules, kind| rules.over(&floor, kind).light.ambient[0];
    let all = LightRules { variables: vec![marked(1, 0.1), marked(1 << 2, 0.2)], halo1: false };
    assert!((ambient(&all, 1) - 0.2 * share).abs() < 1e-5);
    assert!((ambient(&all, 6) - 0.1 * share).abs() < 1e-5);
    let vehicles = LightRules { variables: vec![marked(1 << 2, 0.2)], halo1: false };
    assert_eq!(vehicles.over(&floor, 6), LightRules::default().over(&floor, 6));
}

/// The built-in rule: its lights are the texel's colour at every strength of
/// it, and its two directions are never upright.
#[test]
fn the_built_in_rule_lights_a_map_with_no_tag() {
    let rules = LightRules::default();
    // All of the light from one way, 45 degrees up.
    let half = 0.5f32.sqrt();
    let page = [0.5, 0.25, 0.125];
    let bright = 0.299 * 0.5 + 0.587 * 0.25 + 0.114 * 0.125;
    let lit = rules.over(&FloorTexels { page, base: [0.1, 0.5, 1.0], way: [half, 0.0, half] }, 1).light;
    assert!(near(lit.ambient, page.map(|c| c * 0.3 * (0.7 + 0.48 * bright))), "{lit:?}");
    assert!(near(lit.primary, page.map(|c| c * 0.45)), "{lit:?}");
    assert!(near(lit.primary_direction, [-half, 0.0, -half]), "{lit:?}");
    // The floor's own colour, held to its middle half, twice over.
    assert!(near(lit.secondary, [0.25, 0.25, 0.1875].map(|c| c * 0.35)), "{lit:?}");
    assert!(lit.secondary_direction[2] > 0.0 && lit.secondary_direction[1] > 0.0, "{lit:?}");

    // A floor with no lighting vector is lit from straight up, which the
    // rule keeps 15 degrees off.
    let up = rules.over(&FloorTexels { page, base: [0.5; 3], way: [0.0; 3] }, 6).light;
    assert!(near(up.ambient, page.map(|c| c * 0.3 * (0.7 + 0.05 * bright))), "{up:?}");
    let tilt = 15f32.to_radians();
    assert!(near(up.primary_direction, [-tilt.sin(), 0.0, -tilt.cos()]), "{up:?}");
}

/// A converted Halo 1 level's objects are lit Halo 1's way whatever its
/// globals name.
#[test]
fn a_halo_1_level_keeps_its_own_rule() {
    let rules = LightRules { variables: vec![retail()], halo1: true };
    let lit = rules.over(&FloorTexels { page: [0.5; 3], base: [0.5; 3], way: [0.0, 0.0, 1.0] }, 1).light;
    assert!(near(lit.ambient, [0.215; 3]), "{lit:?}");
    assert!(near(lit.primary, [0.5; 3]), "{lit:?}");
    assert!(near(lit.primary_direction, [0.0, 0.0, -1.0]), "{lit:?}");
}

/// A variable reads from its 0x90 bytes and the functions they point at.
#[test]
fn a_variable_reads_from_its_tag() {
    let mut bytes = vec![0u8; VARIABLE as usize];
    let mut set = |at: usize, word: u32| bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
    set(0, 0x1ffc);
    for (at, value) in [(0x8, 0.0f32), (0x14, 1.0), (0x2c, 0.0), (0x38, 1.0), (0x44, 0.25), (0x50, 0.75), (0x68, 0.06), (0x74, 1.0)] {
        for c in 0..3 {
            set(at + c * 4, value.to_bits());
        }
    }
    set(0x5c, 5f32.to_bits());
    let curves = [(0x24, ramp(0.57, 0.62)), (0x60, ramp(0.55, 0.5)), (0x80, ramp(1.0, 0.3)), (0x88, ramp(0.0, 0.6))];
    for (at, curve) in &curves {
        set(*at, curve.len() as u32);
        set(at + 4, *at as u32);
    }
    let at = |address: u32, size: u32| {
        let curve = curves.iter().find(|(at, _)| *at as u32 == address).ok_or("nothing there")?;
        assert_eq!(size as usize, curve.1.len());
        Ok::<_, String>(curve.1.as_slice())
    };
    assert_eq!(Variable::read(&bytes, &at), Ok(retail()));
    let nowhere = |_: u32, _: u32| Err::<&[u8], _>("nothing there".to_owned());
    assert_eq!(Variable::read(&bytes, &nowhere), Err("nothing there".to_owned()));
}
