//! The terrain builder on invented specs and a scripted game. No game runs.

use std::collections::BTreeMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::*;

fn flat(cells: &[[i32; 2]]) -> Spec {
    Spec {
        cells: cells.to_vec(),
        relief: Relief { amplitude: 0.0, ..Relief::default() },
        join_limit: 20.0,
        ..Spec::default()
    }
}

fn noisy(seed: u32, cells: &[[i32; 2]]) -> Spec {
    Spec {
        seed,
        cells: cells.to_vec(),
        base: 5.0,
        relief: Relief { amplitude: 8.0, scale: 24.0, octaves: 4, ..Relief::default() },
        ..Spec::default()
    }
}

fn one(spec: &Spec) -> Patch {
    build(spec, "t", None).unwrap().patches.remove(0)
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() <= 1.0 / 512.0 + 1e-5, "{a} vs {b}");
}

fn refused(spec: &Spec, what: &str) {
    let e = build(spec, "t", None).unwrap_err();
    assert!(e.contains(what), "{e} does not say {what}");
}

/// Sample `(c, r)` is at world x `ox + c / 2`: the patch's centre is `(32, 32)`.
const MID: usize = 32;

#[test]
fn a_seed_gives_the_same_heights_and_another_gives_others() {
    let a = one(&noisy(7, &[[0, 0]]));
    let b = one(&noisy(7, &[[0, 0]]));
    let c = one(&noisy(8, &[[0, 0]]));
    assert_eq!(a, b);
    assert_ne!(a.heights, c.heights);
}

#[test]
fn neighbouring_cells_share_an_edge_sample_for_sample() {
    let mut spec = noisy(3, &[[0, 0], [1, 0], [0, 1], [1, 1]]);
    spec.features.push(Feature::Hill { at: [32.0, 32.0], radius: 12.0, height: 6.0 });
    let built = build(&spec, "t", None).unwrap();
    assert!(built.report.seams_ok);
    let by = |at: [i32; 2]| built.patches.iter().find(|p| p.at == at).unwrap();
    for r in 0..SAMPLES {
        assert_eq!(by([0, 0]).z(64, r), by([1, 0]).z(0, r));
        assert_eq!(by([0, 1]).z(64, r), by([1, 1]).z(0, r));
    }
    for c in 0..SAMPLES {
        assert_eq!(by([0, 0]).z(c, 64), by([0, 1]).z(c, 0));
        assert_eq!(by([1, 0]).z(c, 64), by([1, 1]).z(c, 0));
    }
}

#[test]
fn a_hill_rises_at_its_centre_and_is_gone_at_its_radius() {
    let mut spec = flat(&[[0, 0]]);
    spec.base = 2.0;
    spec.features.push(Feature::Hill { at: [16.0, 16.0], radius: 8.0, height: 10.0 });
    let p = one(&spec);
    near(p.z(MID, MID), 12.0); // x 16, y 16
    near(p.z(MID + 16, MID), 2.0); // 8 wu east
    near(p.z(MID + 30, MID), 2.0);
    let half = p.z(MID + 8, MID); // 4 wu east
    assert!(half > 2.0 && half < 12.0);
    spec.features[0] = Feature::Hill { at: [16.0, 16.0], radius: 8.0, height: -4.0 };
    near(one(&spec).z(MID, MID), -2.0);
}

#[test]
fn a_pad_is_flat_inside_and_eased_back_outside() {
    let mut spec = noisy(1, &[[0, 0]]);
    spec.features.push(Feature::Pad { at: [16.0, 16.0], radius: 6.0, z: 20.0 });
    let p = one(&spec);
    for dc in [0usize, 4, 8, 12] {
        near(p.z(MID + dc, MID), 20.0); // up to 6 wu east
    }
    near(p.z(MID, MID + 12), 20.0);
    let plain = one(&noisy(1, &[[0, 0]]));
    near(p.z(MID + 15, MID), plain.z(MID + 15, MID)); // 7.5 wu: the ease ends
    let eased = p.z(MID + 13, MID); // 6.5 wu
    assert!(eased < 20.0);
    assert_ne!(eased, plain.z(MID + 13, MID));
}

#[test]
fn a_ramp_is_flat_across_linear_along_and_eased_at_its_sides() {
    let mut spec = flat(&[[0, 0]]);
    spec.features.push(Feature::Ramp { from: [8.0, 16.0, 0.0], to: [24.0, 16.0, 4.0], width: 6.0 });
    let p = one(&spec);
    near(p.z(16, MID), 0.0); // x 8
    near(p.z(MID, MID), 2.0); // x 16
    near(p.z(48, MID), 4.0); // x 24
    near(p.z(40, MID), 3.0); // x 20
    near(p.z(MID, MID + 4), 2.0); // 2 wu across: inside half the width
    let side = p.z(MID, MID + 8); // 4 wu across
    assert!(side > 0.0 && side < 2.0);
    near(p.z(MID, MID + 12), 0.0); // 6 wu across
    near(p.z(64, MID), 0.0); // x 32: 8 wu past the end
}

#[test]
fn a_hole_sets_exactly_the_bits_inside_its_radius() {
    let mut spec = flat(&[[0, 0]]);
    spec.features.push(Feature::Hole { at: [16.0, 16.0], radius: 3.0 });
    let p = one(&spec);
    assert_eq!(p.holes.len(), 512);
    let mut want = 0;
    for r in 0..CELLS {
        for c in 0..CELLS {
            let (x, y) = ((c as f32 + 0.5) / 2.0, (r as f32 + 0.5) / 2.0);
            let inside = ((x - 16.0).powi(2) + (y - 16.0).powi(2)).sqrt() <= 3.0;
            let bit = r * CELLS + c;
            assert_eq!(p.holes[bit / 8] >> (bit % 8) & 1 == 1, inside, "({c}, {r})");
            want += usize::from(inside);
        }
    }
    assert!(want > 100);
    // The hole leaves the heights alone.
    assert_eq!(p.heights, one(&flat(&[[0, 0]])).heights);
}

fn level(at: [f32; 2], n: usize, z: f32) -> Ground {
    Ground { at, step: 1.0, size: [n, n], z: vec![Some(z); n * n] }
}

#[test]
fn the_blend_brings_the_outer_edge_to_the_ground_and_leaves_the_middle() {
    let spec = flat(&[[0, 0]]);
    let ground = level([0.0, 0.0], 33, 10.0);
    let p = build(&spec, "t", Some(&ground)).unwrap().patches.remove(0);
    for k in 0..SAMPLES {
        near(p.z(0, k), 9.75);
        near(p.z(64, k), 9.75);
        near(p.z(k, 0), 9.75);
        near(p.z(k, 64), 9.75);
    }
    near(p.z(MID, MID), 0.0);
    near(p.z(MID, 24), 0.0); // 12 wu from the nearest edge
    let mid_band = p.z(6, MID); // 3 wu in: half the blend
    assert!(mid_band > 0.0 && mid_band < 9.75);
    // No ground, no blend.
    near(one(&spec).z(0, 0), 0.0);
}

#[test]
fn a_shared_edge_is_not_blended_and_a_ground_miss_keeps_the_height() {
    let spec = flat(&[[0, 0], [1, 0]]);
    let ground = level([0.0, 0.0], 65, 10.0);
    let built = build(&spec, "t", Some(&ground)).unwrap();
    assert!(built.report.seams_ok);
    near(built.patches[0].z(64, MID), 0.0);
    near(built.patches[0].z(0, MID), 9.75);
    near(built.patches[1].z(64, MID), 9.75);
    // A hole in the ground at the western edge keeps the terrain's own height.
    let mut missing = level([0.0, 0.0], 65, 10.0);
    for r in 0..65 {
        missing.z[r * 65] = None;
    }
    let p = build(&spec, "t", Some(&missing)).unwrap().patches.remove(0);
    near(p.z(0, MID), 0.0);
    // Past the ground's own box the height is kept too.
    let small = level([0.0, 0.0], 5, 10.0);
    near(build(&spec, "t", Some(&small)).unwrap().patches[1].z(64, 64), 0.0);
}

#[test]
fn a_bilinear_ground_sample() {
    let g = Ground { at: [10.0, 20.0], step: 2.0, size: [2, 2], z: vec![Some(0.0), Some(4.0), Some(8.0), Some(12.0)] };
    near(g.sample(10.0, 20.0).unwrap(), 0.0);
    near(g.sample(12.0, 22.0).unwrap(), 12.0);
    near(g.sample(11.0, 21.0).unwrap(), 6.0);
    assert_eq!(g.sample(9.0, 21.0), None);
    assert_eq!(g.sample(11.0, 23.0), None);
    let mut miss = g.clone();
    miss.z[3] = None;
    assert_eq!(miss.sample(11.0, 21.0), None);
    assert!(Ground { size: [3, 3], ..g }.check().is_err());
}

#[test]
fn steep_cells_weigh_on_steep_and_the_rest_on_flat() {
    let mut spec = flat(&[[0, 0]]);
    spec.materials = Materials { flat: "starter/grass".into(), steep: "starter/rock".into(), steep_deg: 20.0, ..Materials::default() };
    // 20 wu over 32 wu: 32 degrees.
    spec.features.push(Feature::Ramp { from: [0.0, 16.0, 0.0], to: [32.0, 16.0, 20.0], width: 200.0 });
    let built = build(&spec, "t", None).unwrap();
    let p = &built.patches[0];
    assert_eq!(p.materials, ["starter/grass", "starter/rock"]);
    for cell in 0..CELLS * CELLS {
        let w = &p.weights[cell * 4..cell * 4 + 4];
        assert_eq!(w, [0, 255, 0, 0], "cell {cell}");
    }
    assert_eq!(built.report.steep_cells, CELLS * CELLS);
    assert!((built.report.steepest_deg - 32.0).abs() < 1.0);
    // Under the limit the weight stays on flat.
    spec.materials.steep_deg = 45.0;
    let built = build(&spec, "t", None).unwrap();
    assert_eq!(built.report.steep_cells, 0);
    assert!(built.patches[0].weights.chunks(4).all(|w| w == [255, 0, 0, 0]));
    // One name for both: one material.
    spec.materials.steep = spec.materials.flat.clone();
    assert_eq!(build(&spec, "t", None).unwrap().patches[0].materials, ["starter/grass"]);
}

#[test]
fn a_spec_that_cannot_be_built_is_refused() {
    refused(&Spec::default(), "at least one cell");
    let many: Vec<[i32; 2]> = (0..65).map(|i| [i, 0]).collect();
    refused(&flat(&many), "over the most");
    refused(&flat(&[[1, 1], [2, 2], [1, 1]]), "twice");
    refused(&flat(&[[4000, 0]]), "outside");
    let mut s = flat(&[[0, 0]]);
    s.features.push(Feature::Hill { at: [16.0, 16.0], radius: 10.0, height: 200.0 });
    refused(&s, "127.998");
    let mut s = flat(&[[0, 0]]);
    s.base = f32::NAN;
    refused(&s, "finite");
    let mut s = flat(&[[0, 0]]);
    s.relief.amplitude = f32::INFINITY;
    refused(&s, "finite");
    for f in [
        Feature::Hill { at: [0.0, 0.0], radius: 0.0, height: 1.0 },
        Feature::Pad { at: [0.0, 0.0], radius: -1.0, z: 0.0 },
        Feature::Hole { at: [0.0, 0.0], radius: 0.0 },
        Feature::Ramp { from: [0.0, 0.0, 0.0], to: [4.0, 0.0, 1.0], width: 0.0 },
        Feature::Ramp { from: [1.0, 1.0, 0.0], to: [1.0, 1.0, 5.0], width: 2.0 },
    ] {
        let mut s = flat(&[[0, 0]]);
        s.features.push(f);
        assert!(build(&s, "t", None).is_err());
    }
    let mut s = flat(&[[0, 0]]);
    s.features.push(Feature::Pad { at: [f32::NAN, 0.0], radius: 1.0, z: 0.0 });
    refused(&s, "finite");
    let mut s = flat(&[[0, 0]]);
    s.relief.scale = 0.0;
    refused(&s, "relief.scale");
    let mut s = flat(&[[0, 0]]);
    s.relief.octaves = 0;
    refused(&s, "octaves");
    let mut s = flat(&[[0, 0]]);
    s.blend = -1.0;
    refused(&s, "blend");
    assert!(build(&flat(&[[0, 0]]), "", None).is_err());
    assert!(build(&flat(&[[0, 0]]), "caf\u{e9}", None).is_err());
}

#[test]
fn the_wire_has_the_sizes_ids_and_chunks_the_game_takes() {
    let cells: Vec<[i32; 2]> = (0..20).map(|i| [i - 3, -1]).collect();
    let mut spec = noisy(2, &cells);
    spec.features.push(Feature::Hole { at: [-60.0, -16.0], radius: 2.0 });
    let built = build(&spec, "den", None).unwrap();
    let calls = wire(&built, 41);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["patches"].as_array().unwrap().len(), 16);
    assert_eq!(calls[1]["patches"].as_array().unwrap().len(), 4);
    assert!(calls.iter().all(|c| c["epoch"] == 41));
    let first = &calls[0]["patches"][0];
    assert_eq!(first["id"], "den:-3,-1");
    assert_eq!(first["at"], json!([-3, -1]));
    let bytes = |k: &str| STANDARD.decode(first[k].as_str().unwrap()).unwrap();
    let heights = bytes("heights");
    assert_eq!(heights.len(), 8_450);
    assert_eq!(bytes("holes").len(), 512);
    assert_eq!(bytes("weights").len(), 16_384);
    let p = &built.patches[0];
    let back: Vec<u16> = heights.chunks(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    assert_eq!(back, p.heights);
    assert_eq!(first["z0"].as_f64().unwrap(), f64::from(p.z0) / 512.0);
    assert_eq!(first["materials"], json!(["dev"]));
    assert_eq!(bytes("holes"), p.holes);
}

#[test]
fn a_spec_reads_with_its_defaults_and_refuses_what_it_does_not_know() {
    let s: Spec = serde_json::from_value(json!({
        "cells": [[0, 0]],
        "features": [
            {"kind": "hill", "at": [1, 2], "radius": 3, "height": 4},
            {"kind": "ramp", "from": [0, 0, 0], "to": [8, 0, 2], "width": 4},
        ],
    }))
    .unwrap();
    assert_eq!((s.blend, s.materials.steep_deg, s.relief.octaves), (6.0, 35.0, 4));
    assert_eq!(s.features.len(), 2);
    assert!(serde_json::from_value::<Spec>(json!({"cells": [], "bogus": 1})).is_err());
    assert!(serde_json::from_value::<Spec>(json!({"features": [{"kind": "lake"}]})).is_err());
    assert!(serde_json::from_value::<Spec>(
        json!({"features": [{"kind": "hole", "at": [0, 0], "radius": 1, "z": 2}]})
    )
    .is_err());
}

/// A scripted game: the methods it lists, what each answers, every call made.
struct Script {
    answers: BTreeMap<&'static str, Result<Value, String>>,
    ground: Option<fn(f32, f32) -> Option<f32>>,
    calls: Vec<(String, Value)>,
}

impl Script {
    fn game(ground: Option<fn(f32, f32) -> Option<f32>>) -> Script {
        let mut answers = BTreeMap::new();
        answers.insert("edit.map", Ok(json!({"epoch": 9})));
        answers.insert("world.patch.set", Ok(json!({"set": 1, "live": 1})));
        Script { answers, ground, calls: Vec::new() }
    }
}

impl GameLink for Script {
    fn has(&self, method: &str) -> bool {
        self.answers.contains_key(method) || (method == WORLD_GROUND && self.ground.is_some())
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push((method.to_owned(), params));
        if method == WORLD_GROUND && let Some(sample) = self.ground {
            let params = &self.calls.last().unwrap().1;
            let [w, h]: [usize; 2] = serde_json::from_value(params["size"].clone()).unwrap();
            let [x, y]: [f32; 2] = serde_json::from_value(params["at"].clone()).unwrap();
            assert!((1..=4225).contains(&(w * h)), "{w} x {h}");
            assert_eq!(params["live"], false);
            assert_eq!(params["step"], 1);
            let z: Vec<_> = (0..w * h)
                .map(|i| sample(x + (i % w) as f32, y + (i / w) as f32))
                .collect();
            return Ok(json!({"at": [x, y], "size": [w, h], "step": 1, "z": z}));
        }
        self.answers.get(method).cloned().unwrap_or_else(|| Err(format!("{method}: no")))
    }
}

#[test]
fn winter_crown_ground_keeps_world_coordinates_and_misses_across_tile_edges() {
    fn height(x: f32, y: f32) -> Option<f32> {
        (x != 97.0 && y != -31.0).then_some(y * 256.0 + x)
    }
    let mut game = Script::game(Some(height));
    let cells: Vec<_> = (1..=6).flat_map(|x| (-3..=3).map(move |y| [x, y])).collect();
    let ground = read_ground(&mut game, &flat(&cells)).unwrap();
    assert_eq!(ground.at, [32.0, -96.0]);
    assert_eq!(ground.size, [193, 225]);
    assert_eq!(game.calls.len(), 12);
    assert_eq!(game.calls[11].1["size"], json!([63, 30]));
    for (i, z) in ground.z.iter().enumerate() {
        let x = 32.0 + (i % 193) as f32;
        let y = -96.0 + (i / 193) as f32;
        assert_eq!(*z, height(x, y), "at {x}, {y}");
    }
}

#[test]
fn one_sample_remainders_are_valid_but_a_short_reply_stops_before_writing() {
    let mut game = Script::game(Some(|x, y| Some(x + y)));
    let ground = Ground::read(&mut game, [0.0, 0.0], [66, 66], false).unwrap();
    assert_eq!(game.calls[3].1["size"], json!([1, 1]));
    assert_eq!(ground.sample(65.0, 65.0), Some(130.0));

    let mut game = Script::game(None);
    game.answers.insert(WORLD_GROUND, Ok(json!({"at": [0, 0], "size": [33, 33], "step": 1, "z": []})));
    assert!(matches!(run(Some(&mut game), &flat(&[[0, 0]]), "t"), Err(Fail::Game(_))));
    assert!(!game.calls.iter().any(|c| c.0 == PATCH_SET));
}

#[test]
fn without_apply_nothing_is_asked_of_a_game() {
    let v = run(None, &flat(&[[0, 0], [1, 0]]), "t").unwrap();
    assert_eq!(v["report"]["cells"], 2);
    assert_eq!(v["report"]["seams_ok"], true);
    assert_eq!(v["patches"][1]["id"], "t:1,0");
    assert!(v.get("applied").is_none());
}

#[test]
fn applying_asks_the_epoch_and_the_ground_then_sends_each_chunk() {
    let cells: Vec<[i32; 2]> = (0..17).map(|i| [i, 0]).collect();
    let mut game = Script::game(Some(|_, _| Some(10.0)));
    let v = run(Some(&mut game), &flat(&cells), "t").unwrap();
    let names: Vec<&str> = game.calls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names[0], EDIT_MAP);
    assert_eq!(names[1..10], [WORLD_GROUND; 9]);
    assert_eq!(names[10..], [PATCH_SET; 2]);
    let ask = &game.calls[1].1;
    assert_eq!(ask["at"], json!([0.0, 0.0]));
    assert_eq!(ask["step"], 1);
    assert_eq!(ask["size"], json!([65, 33]));
    assert_eq!(game.calls[9].1["size"], json!([25, 33]));
    assert!(game.calls[10..].iter().all(|c| c.1["epoch"] == 9));
    assert_eq!(v["applied"], 17);
    assert_eq!(v["ground"], true);
    assert_eq!(v["game"].as_array().unwrap().len(), 2);
    // The ground reached the heights: the western edge sits under it.
    let first = &game.calls[10].1["patches"][0];
    let heights = STANDARD.decode(first["heights"].as_str().unwrap()).unwrap();
    let z0 = first["z0"].as_f64().unwrap();
    let h = f64::from(u16::from_le_bytes([heights[0], heights[1]]));
    assert!((z0 + h / 512.0 - 9.75).abs() < 0.01);
}

#[test]
fn a_game_without_world_ground_builds_unblended() {
    let mut game = Script::game(None);
    let v = run(Some(&mut game), &flat(&[[0, 0]]), "t").unwrap();
    assert_eq!(v["ground"], false);
    assert_eq!(v["report"]["max"], 0.0);
    assert!(game.calls.iter().all(|c| c.0 != "world.ground"));
}

#[test]
fn a_game_that_cannot_take_the_patches_fails_before_and_after_the_build() {
    let spec = flat(&[[0, 0]]);
    let mut game = Script::game(None);
    game.answers.remove("world.patch.set");
    assert!(matches!(run(Some(&mut game), &spec, "t"), Err(Fail::Game(_))));
    assert!(game.calls.is_empty());

    let mut game = Script::game(None);
    game.answers.insert("edit.map", Ok(json!({"name": "x"})));
    let Err(Fail::Game(e)) = run(Some(&mut game), &spec, "t") else { panic!() };
    assert!(e.contains("epoch"));

    let mut game = Script::game(None);
    game.answers.insert(WORLD_GROUND, Ok(json!({"at": [0, 0]})));
    assert!(matches!(run(Some(&mut game), &spec, "t"), Err(Fail::Game(_))));

    let mut game = Script::game(None);
    game.answers.insert("world.patch.set", Err("world.patch.set: refused".into()));
    let Err(Fail::Game(e)) = run(Some(&mut game), &spec, "t") else { panic!() };
    assert!(e.contains("refused") && e.contains("0 of 1"));

    // A bad spec never reaches the game.
    let mut game = Script::game(None);
    assert!(matches!(run(Some(&mut game), &Spec::default(), "t"), Err(Fail::Invalid(_))));
    assert!(game.calls.is_empty());
}

// ---- landscape: roads, ridges, basins, terraces, materials, relief ----

fn road(points: &[[f32; 2]], width: f32) -> Feature {
    Feature::Road { points: points.to_vec(), width, shoulder: 3.0, grade_deg: 12.0, z: None }
}

/// Two cells side by side, a 6 wu hill at their join, a road along y 16.
fn valley() -> Spec {
    let mut spec = flat(&[[0, 0], [1, 0]]);
    spec.features.push(Feature::Hill { at: [32.0, 16.0], radius: 22.0, height: 6.0 });
    spec.features.push(Feature::Road {
        points: vec![[4.0, 16.0], [32.0, 16.0], [60.0, 16.0]],
        width: 6.0,
        shoulder: 3.0,
        grade_deg: 10.0,
        z: None,
    });
    spec
}

/// The height at world `(x, y)` of a two-cell build (cells `[0,0]`, `[1,0]`).
fn at2(built: &Built, x: f32, y: f32) -> f32 {
    let (i, lx) = if x >= 32.0 { (1, x - 32.0) } else { (0, x) };
    let p = built.patches.iter().find(|p| p.at == [i, 0]).unwrap();
    p.z((lx * 2.0).round() as usize, (y * 2.0).round() as usize)
}

#[test]
fn a_landscape_is_the_same_for_a_seed() {
    let mut spec = noisy(5, &[[0, 0], [1, 0]]);
    spec.relief.ridged = true;
    spec.relief.warp = 0.6;
    spec.features.push(road(&[[4.0, 10.0], [30.0, 20.0], [60.0, 12.0]], 5.0));
    spec.features.push(Feature::Ridge { from: [8.0, 40.0], to: [50.0, 50.0], width: 8.0, height: 3.0 });
    let a = build(&spec, "t", None).unwrap();
    assert_eq!(a, build(&spec, "t", None).unwrap());
    spec.seed = 6;
    assert_ne!(a.patches[0].heights, build(&spec, "t", None).unwrap().patches[0].heights);
}

#[test]
fn a_road_over_a_hill_keeps_its_grade() {
    let built = build(&valley(), "t", None).unwrap();
    let step = 0.5 * 10.0f32.to_radians().tan() + 2.0 / 512.0;
    let mut x = 4.0;
    while x < 59.5 {
        let (a, b) = (at2(&built, x, 16.0), at2(&built, x + 0.5, 16.0));
        assert!((b - a).abs() <= step, "x {x}: {a} to {b}");
        x += 0.5;
    }
    let road = &built.report.roads[0];
    assert!(road.max_grade_deg <= 10.01 && road.length > 55.0 && road.min_width_clear == 6.0);
    assert!(built.report.drivable);
    // The hill is 6 wu high at the join; the road climbs less than it.
    assert!(at2(&built, 32.0, 16.0) < 6.0);
}

#[test]
fn the_bed_is_flat_across_and_the_shoulders_meet_the_ground() {
    let built = build(&valley(), "t", None).unwrap();
    for x in [10.0, 20.0, 44.0] {
        let mid = at2(&built, x, 16.0);
        for dy in [-2.5, -2.0, -1.0, 1.0, 2.0, 2.5] {
            near(at2(&built, x, 16.0 + dy), mid);
        }
        // Over the shoulder (3 to 6 wu out) no neighbouring step passes 0.5 wu.
        let mut y = 19.0;
        while y < 24.0 {
            assert!((at2(&built, x, y + 0.5) - at2(&built, x, y)).abs() <= 0.5);
            y += 0.5;
        }
    }
    // Beyond the shoulder the ground is the hill's own.
    let bare = build(&Spec { features: vec![valley().features[0].clone()], ..valley() }, "t", None).unwrap();
    assert_eq!(at2(&built, 20.0, 30.0), at2(&bare, 20.0, 30.0));
}

#[test]
fn a_road_across_a_seam_leaves_it_equal() {
    let built = build(&valley(), "t", None).unwrap();
    assert!(built.report.seams_ok);
    let (a, b) = (&built.patches[0], &built.patches[1]);
    for r in 0..SAMPLES {
        assert_eq!(a.z(64, r), b.z(0, r));
    }
}

#[test]
fn pinned_ends_set_the_bed_and_an_impossible_pin_is_reported() {
    let mut spec = flat(&[[0, 0], [1, 0]]);
    spec.features.push(Feature::Road {
        points: vec![[4.0, 16.0], [60.0, 16.0]],
        width: 4.0,
        shoulder: 3.0,
        grade_deg: 10.0,
        z: Some([1.0, 6.0]),
    });
    let built = build(&spec, "t", None).unwrap();
    near(at2(&built, 4.0, 16.0), 1.0);
    near(at2(&built, 60.0, 16.0), 6.0);
    assert!(built.report.drivable && built.report.roads[0].max_grade_deg <= 10.01);
    // 56 wu at 10 degrees climbs 9.9 wu at most.
    spec.features[0] = Feature::Road {
        points: vec![[4.0, 16.0], [60.0, 16.0]],
        width: 4.0,
        shoulder: 3.0,
        grade_deg: 10.0,
        z: Some([0.0, 20.0]),
    };
    let built = build(&spec, "t", None).unwrap();
    assert!(!built.report.drivable);
    assert!(built.report.roads[0].max_grade_deg > 10.0);
    near(at2(&built, 60.0, 16.0), 20.0);
}

#[test]
fn a_hole_narrows_the_clear_width() {
    let mut spec = flat(&[[0, 0]]);
    spec.features.push(Feature::Hole { at: [16.0, 21.0], radius: 3.0 });
    spec.features.push(road(&[[2.0, 16.0], [30.0, 16.0]], 8.0));
    let built = build(&spec, "t", None).unwrap();
    near(built.report.roads[0].min_width_clear, 4.0);
}

#[test]
fn a_ridge_rises_along_its_line_and_falls_to_half_its_width() {
    let mut spec = flat(&[[0, 0]]);
    spec.features.push(Feature::Ridge { from: [8.0, 16.0], to: [24.0, 16.0], width: 8.0, height: 5.0 });
    let p = one(&spec);
    near(p.z(MID, MID), 5.0);
    near(p.z(MID, MID + 3), 5.0); // 1.5 wu off: on the crest
    near(p.z(MID, MID + 6), 2.5); // 3 wu off: half way down
    near(p.z(MID, MID + 8), 0.0); // 4 wu off
    near(p.z(MID + 30, MID), 0.0); // 7 wu past the end
}

#[test]
fn a_basin_has_a_flat_floor_and_meets_the_terrain_at_its_radius() {
    let mut spec = flat(&[[0, 0]]);
    spec.base = 2.0;
    spec.features.push(Feature::Basin { at: [16.0, 16.0], radius: 10.0, depth: 3.0, floor: 4.0 });
    let p = one(&spec);
    near(p.z(MID, MID), -1.0);
    near(p.z(MID + 8, MID), -1.0); // 4 wu: the floor's edge
    near(p.z(MID + 14, MID), 0.5); // 7 wu: half way up
    near(p.z(MID + 20, MID), 2.0); // 10 wu
}

#[test]
fn a_terrace_steps_down_from_its_centre_to_its_outer_tread() {
    let mut spec = flat(&[[0, 0]]);
    spec.features.push(Feature::Terrace { at: [16.0, 16.0], radius: 12.0, z: 2.0, steps: 3, rise: 1.0 });
    let p = one(&spec);
    near(p.z(MID, MID), 4.0);
    near(p.z(MID + 12, MID), 3.0); // 6 wu: the middle tread
    near(p.z(MID + 19, MID), 2.0); // 9.5 wu: the outer tread
    near(p.z(MID + 24, MID), 0.0); // the radius
    near(p.z(MID + 30, MID), 0.0);
}

#[test]
fn a_patch_with_all_four_materials_lists_them_in_order() {
    let mut spec = flat(&[[0, 0]]);
    spec.materials = Materials {
        flat: "a".into(),
        steep: "b".into(),
        steep_deg: 35.0,
        road: Some("c".into()),
        peak: Some("d".into()),
        peak_z: Some(8.0),
    };
    spec.features.push(Feature::Hill { at: [16.0, 16.0], radius: 14.0, height: 12.0 });
    spec.features.push(road(&[[0.0, 4.0], [32.0, 4.0]], 4.0));
    let p = one(&spec);
    assert_eq!(p.materials, ["a", "b", "c", "d"]);
    let w = |x: f32, y: f32| {
        let cell = (y * 2.0) as usize * CELLS + (x * 2.0) as usize;
        p.weights[cell * 4..cell * 4 + 4].to_vec()
    };
    assert_eq!(w(16.2, 16.2), [0, 0, 0, 255]); // the summit
    assert_eq!(w(16.2, 10.2), [0, 255, 0, 0]); // the flank
    assert_eq!(w(28.2, 4.2), [0, 0, 255, 0]); // the road
    assert_eq!(w(28.2, 28.2), [255, 0, 0, 0]); // the plain
    // Without a peak or road in a patch they are not listed.
    let mut plain = flat(&[[0, 0]]);
    plain.materials = spec.materials.clone();
    assert_eq!(one(&plain).materials, ["a", "b"]);
    plain.features.push(road(&[[0.0, 4.0], [32.0, 4.0]], 4.0));
    assert_eq!(one(&plain).materials, ["a", "b", "c"]);
}

#[test]
fn ridged_relief_never_falls_under_the_base_and_warp_moves_the_noise() {
    let mut spec = noisy(4, &[[0, 0]]);
    let plain = one(&spec);
    spec.relief.warp = 0.8;
    let warped = one(&spec);
    assert_ne!(plain.heights, warped.heights);
    spec.relief.warp = 0.0;
    spec.relief.ridged = true;
    let ridged = one(&spec);
    assert_ne!(plain.heights, ridged.heights);
    assert!(ridged.lowest() >= 5.0 - 0.01);
}

#[test]
fn the_report_gives_the_steepest_step_and_no_roads_is_drivable() {
    let built = build(&flat(&[[0, 0]]), "t", None).unwrap();
    assert!(built.report.drivable && built.report.roads.is_empty());
    assert_eq!(built.report.max_slope_deg, 0.0);
    let mut spec = flat(&[[0, 0]]);
    spec.features.push(Feature::Hill { at: [16.0, 16.0], radius: 8.0, height: 10.0 });
    assert!(build(&spec, "t", None).unwrap().report.max_slope_deg > 40.0);
}

#[test]
fn the_new_limits_are_refused() {
    let with = |f: Feature| {
        let mut s = flat(&[[0, 0]]);
        s.features.push(f);
        s
    };
    let pts = [[2.0, 16.0], [30.0, 16.0]];
    let r = |width: f32, shoulder: f32, grade_deg: f32| Feature::Road {
        points: pts.to_vec(),
        width,
        shoulder,
        grade_deg,
        z: None,
    };
    refused(&with(road(&pts[..1], 6.0)), "points");
    refused(&with(road(&[[0.0, 0.0]; 17], 6.0)), "points");
    refused(&with(road(&[[1.0, 1.0], [1.0, 1.0]], 6.0)), "differ");
    refused(&with(r(1.9, 3.0, 12.0)), "width");
    refused(&with(r(16.5, 3.0, 12.0)), "width");
    refused(&with(r(6.0, -1.0, 12.0)), "shoulder");
    refused(&with(r(6.0, 3.0, 31.0)), "grade_deg");
    refused(&with(r(6.0, 3.0, 0.0)), "grade_deg");
    refused(&with(Feature::Road { points: pts.to_vec(), width: 6.0, shoulder: 3.0, grade_deg: 12.0, z: Some([f32::NAN, 0.0]) }), "finite");
    refused(&with(road(&[[2.0, 2.0], [20.0, 3.0], [2.0, 4.0]], 8.0)), "bend");
    refused(&with(Feature::Ridge { from: [0.0, 0.0], to: [9.0, 0.0], width: 0.0, height: 1.0 }), "width");
    refused(&with(Feature::Basin { at: [16.0, 16.0], radius: 5.0, depth: 1.0, floor: 5.0 }), "floor");
    refused(&with(Feature::Basin { at: [16.0, 16.0], radius: 5.0, depth: 1.0, floor: -1.0 }), "floor");
    for steps in [0, 7] {
        refused(&with(Feature::Terrace { at: [16.0, 16.0], radius: 8.0, z: 0.0, steps, rise: 1.0 }), "steps");
    }
    let mut s = flat(&[[0, 0]]);
    s.materials.peak = Some("p".into());
    refused(&s, "peak_z");
    let mut s = flat(&[[0, 0]]);
    s.materials.peak_z = Some(3.0);
    refused(&s, "peak_z");
    let mut s = flat(&[[0, 0]]);
    s.relief.warp = 1.5;
    refused(&s, "warp");
    let mut s = flat(&[[0, 0]]);
    s.materials.road = Some(String::new());
    refused(&s, "materials.road");
}

#[test]
fn the_new_features_read_from_json_with_their_defaults() {
    let s: Spec = serde_json::from_value(json!({
        "cells": [[0, 0]],
        "materials": {"road": "r", "peak": "p", "peak_z": 9},
        "relief": {"ridged": true, "warp": 0.5},
        "features": [
            {"kind": "road", "points": [[0, 0], [9, 0]], "width": 4},
            {"kind": "ridge", "from": [0, 0], "to": [5, 5], "width": 4, "height": 2},
            {"kind": "basin", "at": [1, 1], "radius": 5, "depth": 2, "floor": 1},
            {"kind": "terrace", "at": [1, 1], "radius": 6, "z": 0, "steps": 3, "rise": 1},
        ],
    }))
    .unwrap();
    let Feature::Road { shoulder, grade_deg, z, .. } = &s.features[0] else { panic!() };
    assert_eq!((*shoulder, *grade_deg, *z), (2.0, 12.0, None));
    assert!(s.relief.ridged && s.materials.peak_z == Some(9.0));
    assert!(serde_json::from_value::<Spec>(
        json!({"features": [{"kind": "road", "points": [[0, 0], [9, 0]], "width": 4, "camber": 1}]})
    )
    .is_err());
}

// ---- joining the level's ground: cliffs, drops, walls ----

/// The default join limit on a flat spec, for the cases that need it.
fn limited(cells: &[[i32; 2]], base: f32) -> Spec {
    Spec { base, join_limit: 3.0, ..flat(cells) }
}

/// A ground of `n` x `n` samples at 1 wu from the origin, `z(x, y)` high.
fn ground_of(n: usize, z: impl Fn(f32, f32) -> Option<f32>) -> Ground {
    let mut v = Vec::with_capacity(n * n);
    for r in 0..n {
        for c in 0..n {
            v.push(z(c as f32, r as f32));
        }
    }
    Ground { at: [0.0, 0.0], step: 1.0, size: [n, n], z: v }
}

/// A 60 wu cliff from y 28 northward, level ground (z 2) elsewhere.
fn cliff_ground(n: usize) -> Ground {
    ground_of(n, |_, y| Some(if y >= 28.0 { 60.0 } else { 2.0 }))
}

#[test]
fn a_cliff_at_the_edge_is_tucked_under_not_climbed() {
    let spec = limited(&[[0, 0]], 2.0);
    let dry = build(&spec, "t", None).unwrap();
    let built = build(&spec, "t", Some(&cliff_ground(33))).unwrap();
    assert!((built.report.max - dry.report.max).abs() <= 0.5, "{}", built.report.max);
    assert!(built.report.tucked > 0);
    assert!(built.report.joined > 0);
    assert_eq!(built.report.overhang, 0);
    assert!(built.report.steepest_deg <= 75.0, "{}", built.report.steepest_deg);
    assert!(!built.report.walls);
    // The north edge keeps the shaped height; the south edge meets the ground.
    near(built.patches[0].z(MID, 64), 2.0);
    near(built.patches[0].z(MID, 0), 1.75);
}

#[test]
fn a_tuck_is_smooth_along_the_edge() {
    let spec = limited(&[[0, 0]], 2.0);
    let p = build(&spec, "t", Some(&cliff_ground(33))).unwrap().patches.remove(0);
    for k in 1..SAMPLES {
        assert!((p.z(0, k) - p.z(0, k - 1)).abs() < 0.3, "west edge at {k}");
    }
    assert!(build(&spec, "t", Some(&cliff_ground(33))).unwrap().report.max_slope_deg < 60.0);
}

#[test]
fn a_ground_that_is_not_there_is_tucked_too() {
    let spec = limited(&[[0, 0]], 2.0);
    let hole = ground_of(33, |x, _| if x < 3.0 { None } else { Some(2.0) });
    let built = build(&spec, "t", Some(&hole)).unwrap();
    assert!(built.report.tucked > 0 && built.report.joined > 0);
    near(built.patches[0].z(0, MID), 2.0);
}

#[test]
fn a_drop_at_the_edge_eases_down_by_the_join_limit() {
    let spec = limited(&[[0, 0]], 2.0);
    let drop = ground_of(33, |_, _| Some(-10.0));
    let built = build(&spec, "t", Some(&drop)).unwrap();
    assert_eq!(built.report.overhang, 4 * 64);
    assert_eq!((built.report.tucked, built.report.joined), (0, 0));
    let p = &built.patches[0];
    near(p.z(0, MID), -1.0);
    near(p.z(MID, MID), 2.0);
    let mut wide = spec.clone();
    wide.join_limit = 20.0;
    let joined = build(&wide, "t", Some(&drop)).unwrap();
    assert_eq!((joined.report.overhang, joined.report.joined), (0, 4 * 64));
    near(joined.patches[0].z(0, MID), -10.25);
}

#[test]
fn level_ground_within_the_limit_joins_every_edge_sample() {
    let spec = limited(&[[0, 0]], 2.0);
    let built = build(&spec, "t", Some(&ground_of(33, |_, _| Some(4.0)))).unwrap();
    assert_eq!(built.report.joined, 4 * 64);
    assert_eq!((built.report.tucked, built.report.overhang), (0, 0));
    near(built.patches[0].z(0, MID), 3.75);
    let dry = build(&spec, "t", None).unwrap();
    assert_eq!((dry.report.joined, dry.report.tucked, dry.report.overhang), (0, 0, 0));
}

#[test]
fn seams_still_match_with_a_cliff_across_two_cells() {
    let mut spec = limited(&[[0, 0], [1, 0]], 2.0);
    spec.features.push(Feature::Hill { at: [32.0, 16.0], radius: 10.0, height: 1.0 });
    let ground = ground_of(65, |x, y| Some(if y >= 28.0 && x < 40.0 { 60.0 } else { 2.0 }));
    let built = build(&spec, "t", Some(&ground)).unwrap();
    assert!(built.report.seams_ok);
    assert!(built.report.tucked > 0);
    for r in 0..SAMPLES {
        assert_eq!(built.patches[0].z(64, r), built.patches[1].z(0, r));
    }
}

#[test]
fn walls_are_reported_and_apply_refuses_them() {
    let mut spec = flat(&[[0, 0]]);
    spec.features.push(Feature::Pad { at: [16.0, 16.0], radius: 3.0, z: 20.0 });
    let v = run(None, &spec, "t").unwrap();
    assert_eq!(v["report"]["walls"], true);
    let mut game = Script::game(None);
    let Err(Fail::Invalid(e)) = run(Some(&mut game), &spec, "t") else { panic!() };
    assert!(e.contains("walls") && e.contains("cell [0, 0]") && e.contains("degrees"), "{e}");
    assert!(game.calls.iter().all(|c| c.0 != "world.patch.set"));
    spec.allow_walls = true;
    let mut game = Script::game(None);
    assert_eq!(run(Some(&mut game), &spec, "t").unwrap()["applied"], 1);
    // A gentle build has none.
    assert_eq!(run(None, &flat(&[[0, 0]]), "t").unwrap()["report"]["walls"], false);
}

#[test]
fn the_join_limit_and_allow_walls_are_validated() {
    for bad in [0.4, 20.5, f32::NAN, f32::INFINITY, -3.0] {
        let mut s = flat(&[[0, 0]]);
        s.join_limit = bad;
        refused(&s, "join_limit");
    }
    for ok in [0.5, 3.0, 20.0] {
        let mut s = flat(&[[0, 0]]);
        s.join_limit = ok;
        assert!(build(&s, "t", None).is_ok());
    }
    let s: Spec = serde_json::from_value(json!({"cells": [[0, 0]]})).unwrap();
    assert_eq!((s.join_limit, s.allow_walls), (3.0, false));
    let s: Spec =
        serde_json::from_value(json!({"cells": [[0, 0]], "join_limit": 8, "allow_walls": true})).unwrap();
    assert_eq!((s.join_limit, s.allow_walls), (8.0, true));
    assert!(serde_json::from_value::<Spec>(json!({"allow_walls": "yes"})).is_err());
}
