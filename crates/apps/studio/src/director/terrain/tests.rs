//! The terrain builder on invented specs and a scripted game. No game runs.

use std::collections::BTreeMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::*;

fn flat(cells: &[[i32; 2]]) -> Spec {
    Spec {
        cells: cells.to_vec(),
        relief: Relief { amplitude: 0.0, ..Relief::default() },
        ..Spec::default()
    }
}

fn noisy(seed: u32, cells: &[[i32; 2]]) -> Spec {
    Spec {
        seed,
        cells: cells.to_vec(),
        base: 5.0,
        relief: Relief { amplitude: 8.0, scale: 24.0, octaves: 4 },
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
    spec.materials = Materials { flat: "starter/grass".into(), steep: "starter/rock".into(), steep_deg: 20.0 };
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
    calls: Vec<(String, Value)>,
}

impl Script {
    fn game(ground: Option<Value>) -> Script {
        let mut answers = BTreeMap::new();
        answers.insert("edit.map", Ok(json!({"epoch": 9})));
        answers.insert("world.patch.set", Ok(json!({"set": 1, "live": 1})));
        if let Some(g) = ground {
            answers.insert("world.ground", Ok(g));
        }
        Script { answers, calls: Vec::new() }
    }
}

impl GameLink for Script {
    fn has(&self, method: &str) -> bool {
        self.answers.contains_key(method)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push((method.to_owned(), params));
        self.answers.get(method).cloned().unwrap_or_else(|| Err(format!("{method}: no")))
    }
}

fn ground_reply(n: usize, z: f32) -> Value {
    json!({"at": [0.0, 0.0], "step": 1.0, "size": [n, n], "z": vec![json!(z); n * n]})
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
    let mut game = Script::game(Some(ground_reply(545, 10.0)));
    let v = run(Some(&mut game), &flat(&cells), "t").unwrap();
    let names: Vec<&str> = game.calls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names, ["edit.map", "world.ground", "world.patch.set", "world.patch.set"]);
    let ask = &game.calls[1].1;
    assert_eq!(ask["at"], json!([0.0, 0.0]));
    assert_eq!(ask["step"], 1);
    assert_eq!(ask["size"], json!([545, 33]));
    assert!(game.calls[2..].iter().all(|c| c.1["epoch"] == 9));
    assert_eq!(v["applied"], 17);
    assert_eq!(v["ground"], true);
    assert_eq!(v["game"].as_array().unwrap().len(), 2);
    // The ground reached the heights: the western edge sits under it.
    let first = &game.calls[2].1["patches"][0];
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

    let mut game = Script::game(Some(json!({"at": [0, 0]})));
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
