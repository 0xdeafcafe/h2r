use super::mlp::Mlp;
use super::*;
use pathfind::metrics::FEATURES;

fn feature(region: &Region, name: &str) -> f32 {
    let k = FEATURES.iter().position(|f| *f == name).unwrap();
    let tiles = region.tiles();
    assert!(!tiles.is_empty(), "no spaces measured");
    tiles.iter().map(|t| t.features[k]).sum::<f32>() / tiles.len() as f32
}

fn extremes() -> Vec<(&'static str, Controls)> {
    let d = Controls::default();
    vec![
        ("middle", d),
        ("zero", Controls([0.; CONTROLS.len()])),
        ("one", Controls([1.; CONTROLS.len()])),
        ("corridors", d.with(ENCLOSURE, 1.).with(ROOF_SHARE, 1.).with(SPAN, 0.).with(LEVEL, 1.).with(ROUGHNESS, 0.).with(CAVE, 0.)),
        ("cave", d.with(CAVE, 1.).with(ENCLOSURE, 0.8)),
        ("cliffs", d.with(TIERS, 0.4).with(RISE, 0.5).with(SHARPNESS, 1.).with(LAYOUT, 0.)),
        ("terraces", d.with(TIERS, 0.2).with(RISE, 0.5).with(SHARPNESS, 1.).with(LAYOUT, 1.)),
    ]
}

#[test]
fn region_build_is_deterministic() {
    let c = Controls::default().with(CLUTTER, 0.8).with(CAVE, 0.4);
    let (a, b) = (build(&c, 2, 7), build(&c, 2, 7));
    assert_eq!(a, b);
    assert_ne!(a.patches, build(&c, 2, 8).patches);
}

#[test]
fn region_route_crosses_walkably_and_reaches_its_floors() {
    for (name, c) in extremes() {
        for seed in [2, 1, 3] {
            let r = build(&c, 3, seed);
            assert!(r.route_ok, "{name} seed {seed}: route blocked or too steep");
            let (first, last) = (r.route[0], *r.route.last().unwrap());
            assert!(first[0] < 0.01 && (first[1] - MID).abs() < 0.01, "{name}: enters at {first:?}");
            assert!((last[0] - WIDTH).abs() < 0.01 && (last[1] - MID).abs() < 0.01, "{name}: leaves at {last:?}");
            // Every control at 1 is six 10 wu cliffs in 64 wu, leaving no run
            // for a ramp, under 3 wu bumps too steep to stand on: the loss
            // charges the floors left out (`fit::REACH_WEIGHT`).
            let floor = if name == "one" { 0.15 } else { 0.5 };
            assert!(r.reach > floor, "{name} seed {seed}: reach {}", r.reach);
            assert_eq!(r.patches.len(), PATCHES * PATCHES);
            for p in &r.patches {
                assert_eq!(p.heights.len(), SAMPLES * SAMPLES);
                assert_eq!(p.weights.len(), CELLS * CELLS * 4);
            }
            for i in &r.instances {
                assert!(i.hulls.len() <= site::MAX_HULLS);
            }
        }
    }
}

#[test]
fn region_enclosure_and_roofs_make_inside_spaces() {
    let base = Controls::default().with(SPAN, 0.35).with(CAVE, 0.).with(CEILING, 0.3);
    let open = build(&base.with(ENCLOSURE, 0.).with(ROOF_SHARE, 0.), 5, 1);
    let shut = build(&base.with(ENCLOSURE, 1.).with(ROOF_SHARE, 1.), 5, 1);
    let (a, b) = (feature(&open, "inside"), feature(&shut, "inside"));
    assert!(a < 0.1 && b > a + 0.4, "inside open {a} shut {b}");
    let (a, b) = (feature(&open, "ceiling"), feature(&shut, "ceiling"));
    assert!(b < a - 0.3, "ceiling open {a} shut {b}");
}

#[test]
fn region_span_runs_from_corridor_to_field() {
    let base = Controls::default().with(ENCLOSURE, 1.).with(ROOF_SHARE, 0.).with(CAVE, 0.).with(TIERS, 0.).with(PLATEAU, 1.).with(ROUGHNESS, 0.).with(CLUTTER, 0.);
    let narrow = feature(&build(&base.with(SPAN, 0.), 5, 1), "span");
    let wide = feature(&build(&base.with(SPAN, 1.), 5, 1), "span");
    assert!(wide > narrow + 0.3, "span corridor {narrow} field {wide}");
}

#[test]
fn region_tiers_and_sharpness_make_drops() {
    let flat = Controls::default().with(TIERS, 0.).with(PLATEAU, 1.).with(ROUGHNESS, 0.).with(ENCLOSURE, 0.).with(ROOF_SHARE, 0.).with(CAVE, 0.);
    let cliffs = flat.with(TIERS, 0.6).with(RISE, 1.).with(SHARPNESS, 1.);
    let (a, b) = (feature(&build(&flat, 3, 1), "flat"), feature(&build(&cliffs, 3, 1), "flat"));
    assert!(a > 0.8 && b < a - 0.3, "flat share: flat {a} cliffs {b}");
}

#[test]
fn region_perceptron_learns_a_smooth_map() {
    let data: Vec<(Vec<f32>, Vec<f32>)> =
        (0..64).map(|k| k as f32 / 63.).map(|x| (vec![x, 1. - x], vec![0.2 + 0.6 * x, 0.8 - 0.6 * x * x])).collect();
    let mut m = Mlp::new(2, 8, 2, 3);
    let before = m.error(&data);
    let after = m.train(&data, 400, 1e-2, 1);
    assert!(after < before * 0.1 && after < 2e-3, "mse {before} -> {after}");
    assert_eq!(Mlp::from_json(&m.to_json()).map(|n| n.outputs), Some(2));
}
