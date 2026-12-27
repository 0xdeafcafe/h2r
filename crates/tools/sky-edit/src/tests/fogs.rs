//! The air's two ramps, mist, and the presets.

use super::{keyed, near, plain};
use crate::fogs::{self, Ground};
use crate::mist::{SIDE, STEPS, grain};
use crate::{Beyond, Dab, Drift, Fog, Mist, Op, Patches, Plans, Shape, Shows, Sky, Tint, Vec3, Veils, Worth};

const HOUR: f32 = 12.0;

/// A mist 20 across round the middle of the map, whole and still.
fn mist(id: &str) -> Mist {
    let shape = Shape::Rectangle { at: [0.0; 2], size: [20.0; 2], turn: 0.0 };
    Mist {
        edge: 0.0,
        top: 0.0,
        sight: 10.0.into(),
        patches: Patches { torn: 0.0, size: 4.0, seed: 3 },
        drift: Drift::Own { towards: 0.0, speed: 0.0 },
        ..Mist::new(id, shape, 0.0, 4.0)
    }
}

fn misty(mist: Vec<Mist>) -> Sky {
    Sky { mist, ..plain([0.5; 3]) }
}

fn veils(sky: &Sky, hour: f32) -> Veils {
    sky.at(hour, 0.0, None).expect("a sky").veils(&mut Plans::default())
}

#[test]
fn two_ramps_lie_over_each_other_as_the_game_has_them() {
    let (red, blue): (Vec3, Vec3) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let beyond =
        Beyond { colour: Tint::Own(blue.into()), starts: 100.0.into(), full: 200.0.into(), thickest: 0.8.into() };
    let air = Fog { colour: Tint::Own(red.into()), beyond: Some(beyond), ..Fog::everywhere("air", 0.0, 50.0, 0.5) };
    let sky = Sky { fog: vec![air], ..plain([0.5; 3]) };
    let now = sky.at(HOUR, 0.0, None).expect("a sky");
    let seen = |far: f32| sky.air(HOUR, [0.0; 3]).between([0.0; 3], [far, 0.0, 0.0], &now);
    assert_eq!(seen(50.0), (red, 0.5));
    // a = 0.5 and b = 0.4: red 0.5 * 0.6, blue 0.4, together 1 - 0.5 * 0.6.
    let (colour, hides) = seen(150.0);
    assert!((hides - 0.7).abs() < 1e-5 && near(colour, [0.3 / 0.7, 0.0, 0.4 / 0.7], 1e-4), "{colour:?} {hides}");
    let ramps = sky.air(HOUR, [0.0; 3]).ramps([0.0; 3], &now);
    let (a, b) = (ramps.near.expect("near"), ramps.beyond.expect("beyond"));
    assert_eq!((a.colour, a.full, a.thickest, b.colour, b.starts, b.thickest), (red, 50.0, 0.5, blue, 100.0, 0.8));
    for far in [20.0, 120.0, 150.0, 900.0] {
        assert!((ramps.hides(far) - seen(far).1).abs() < 1e-5, "{far}");
    }
}

#[test]
fn a_gradient_by_height_colours_the_fog_there() {
    let green = [0.0, 1.0, 0.0];
    let heights = key_curves::Curve::new(vec![
        key_curves::Key::new(0.0, [0.0, 1.0, 0.0, 1.0]),
        key_curves::Key::new(10.0, [0.0, 1.0, 0.0, 0.0]),
    ]);
    let air = Fog {
        colour: Tint::Own([1.0, 0.0, 0.0].into()),
        heights: Some(key_curves::Keyed::Curve(heights.expect("keys"))),
        ..Fog::everywhere("air", 0.0, 10.0, 0.5)
    };
    let sky = Sky { fog: vec![air], ..plain([0.5; 3]) };
    let now = sky.at(HOUR, 0.0, None).expect("a sky");
    let seen = |z: f32| sky.air(HOUR, [0.0; 3]).between([0.0; 3], [100.0, 0.0, z], &now);
    assert!(near(seen(0.0).0, green, 1e-5) && near(seen(5.0).0, [0.5, 0.5, 0.0], 1e-5));
    assert!(near(seen(20.0).0, [1.0, 0.0, 0.0], 1e-5) && (seen(20.0).1 - 0.5).abs() < 1e-5);
}

#[test]
fn how_far_one_sees_is_dragged_to_a_distance() {
    let fog = Fog { full: keyed(&[(6.0, 40.0), (12.0, 100.0)]), ..Fog::everywhere("air", 0.0, 100.0, 1.0) };
    let sight = |fog: &Fog| {
        let sky = Sky { fog: vec![fog.clone()], ..plain([0.5; 3]) };
        sky.air(HOUR, [0.0; 3]).sight([0.0; 3]).expect("fog")
    };
    let was = sight(&fog);
    assert!((was.far - 90.0).abs() < 1e-2 && was.hides == 0.9);
    let next = fog.stretched(45.0 / was.far);
    assert!((sight(&next).far - 45.0).abs() < 0.05);
    // At every hour, not only at this one.
    assert!((next.full.at(6.0) - 20.0).abs() < 1e-3);
    // Air that never hides so much says how much it does.
    let thin = sight(&Fog::everywhere("air", 0.0, 100.0, 0.4));
    assert!(thin.far == 100.0 && (thin.hides - 0.4).abs() < 1e-5);
    assert!(plain([0.5; 3]).air(HOUR, [0.0; 3]).sight([0.0; 3]).is_none());
}

#[test]
fn mist_hides_what_is_behind_it_and_nothing_beside_it() {
    let sky = misty(vec![mist("m")]);
    let veils = veils(&sky, HOUR);
    let hides = |a: Vec3, b: Vec3| veils.between(a, b, 0.0).1;
    // Through ten units of it, one sees one part in 20.
    assert!((hides([0.0, 0.0, 2.0], [10.0, 0.0, 2.0]) - 0.9502).abs() < 1e-3);
    // From outside, only what of the line is in it counts.
    let across = hides([-60.0, 0.0, 2.0], [60.0, 0.0, 2.0]);
    assert!((across - (1.0 - (-6.0f32).exp())).abs() < 1e-3, "{across}");
    assert_eq!(hides([-60.0, 0.0, 5.0], [60.0, 0.0, 5.0]), 0.0);
    assert_eq!(hides([-60.0, 11.0, 2.0], [60.0, 11.0, 2.0]), 0.0);
    // It has the sky's colour until it has its own.
    assert!(near(veils.between([0.0, 0.0, 2.0], [9.0, 0.0, 2.0], 0.0).0, [0.5; 3], 1e-3));
}

#[test]
fn mist_thins_out_at_its_sides_and_its_top() {
    let soft = Mist { edge: 5.0, top: 1.0, ..mist("m") };
    let veils = veils(&misty(vec![soft]), HOUR);
    let at = |x: f32, z: f32| veils.mists[0].thick_at([x, 0.0, z], 0.0);
    let whole = at(0.0, 0.01);
    assert!((whole - 0.3).abs() < 1e-3);
    assert!((at(7.5, 0.01) / whole - 0.5).abs() < 0.06, "half of it halfway in: {}", at(7.5, 0.01));
    assert!((at(0.0, 2.0) / whole - 0.5).abs() < 1e-2);
    assert!(at(9.9, 0.01) < 0.02 && at(0.0, 3.9) < 0.01);
}

#[test]
fn mist_lies_at_dawn_and_is_gone_by_noon() {
    let sky = misty(vec![Mist {
        amount: keyed(&[(5.0, 1.0), (11.0, 0.0)]),
        ceiling: keyed(&[(5.0, 2.0), (9.0, 6.0)]),
        ..mist("m")
    }]);
    assert_eq!(veils(&sky, 5.0).mists[0].ceiling, 2.0);
    let later = veils(&sky, 8.0);
    assert!((later.mists[0].thick - 0.15).abs() < 1e-4 && (later.mists[0].ceiling - 5.0).abs() < 1e-3);
    assert!(veils(&sky, 11.0).mists.is_empty());
}

#[test]
fn a_brush_thins_and_thickens_where_it_went() {
    let one = mist("m");
    let thin = one.dabbed(&[Dab { at: [5.0, 5.0], radius: 4.0, by: -1.0 }]);
    let at = |m: &Mist, p: [f32; 2]| veils(&misty(vec![m.clone()]), HOUR).mists[0].thick_at([p[0], p[1], 1.0], 0.0);
    assert!(at(&thin, [5.0, 5.0]) < 0.02 && (at(&thin, [-5.0, 5.0]) - at(&one, [-5.0, 5.0])).abs() < 1e-4);
    let thick = one.dabbed(&[Dab { at: [5.0, 5.0], radius: 4.0, by: 1.0 }]);
    assert!(at(&thick, [5.0, 5.0]) > 1.9 * at(&one, [5.0, 5.0]));
    // Its brush turns and moves with it.
    let mut moved = thin.clone();
    moved.shape = Shape::Rectangle { at: [100.0, 0.0], size: [20.0; 2], turn: 90.0 };
    assert!(at(&moved, [95.0, 5.0]) < 0.02 && at(&moved, [105.0, 5.0]) > 0.25);
    // Brushed back it has none, and a brushed one survives its file.
    let back = thin.dabbed(&[Dab { at: [5.0, 5.0], radius: 1e6, by: 2.0 }]);
    assert!(back.brushed.is_some());
    let text = serde_json::to_string(&thin).expect("a file");
    assert_eq!(serde_json::from_str::<Mist>(&text).expect("read"), thin);
    assert!(serde_json::from_str::<Mist>(&text.replace("8080", "80")).is_err());
}

#[test]
fn patches_leave_gaps_drift_and_keep_their_mean() {
    let torn = Mist {
        patches: Patches { torn: 1.0, size: 3.0, seed: 3 },
        drift: Drift::Own { towards: 0.0, speed: 2.0 },
        ..mist("m")
    };
    let veils = veils(&misty(vec![torn]), HOUR);
    let one = &veils.mists[0];
    let places: Vec<Vec3> =
        (0..4_000).map(|k| [(k % 100) as f32 * 0.19 - 9.4, (k / 100) as f32 * 0.45 - 9.0, 1.7]).collect();
    let thick: Vec<f32> = places.iter().map(|p| one.thick_at(*p, 0.0) / one.thick).collect();
    let mean = thick.iter().sum::<f32>() / thick.len() as f32;
    assert!((0.6..1.4).contains(&mean), "{mean}");
    assert!(thick.iter().any(|v| *v < 0.05) && thick.iter().any(|v| *v > 1.8));
    // What is here now was 2 units back a second ago, but for the finer
    // reading, which is slower.
    let (mut moved, mut stood) = (0.0, 0.0);
    for p in &places[..2_000] {
        let now = one.thick_at(*p, 1.0);
        if p[0] - 2.0 > -9.5 {
            moved += (now - one.thick_at([p[0] - 2.0, p[1], p[2]], 0.0)).abs();
            stood += (now - one.thick_at(*p, 0.0)).abs();
        }
    }
    assert!(moved < 0.85 * stood, "{moved} against {stood}");
}

#[test]
fn the_noise_repeats_with_no_seam() {
    let g = grain();
    assert_eq!(g.len(), 32 * 32 * 32);
    let step = |a: usize, b: usize| (i32::from(g[a]) - i32::from(g[b])).abs();
    let inner = (0..31).map(|x| step(x, x + 1)).max().unwrap();
    assert!(step(31, 0) <= inner.max(40), "{} at the seam, {inner} inside", step(31, 0));
    assert_eq!((SIDE, STEPS), (64, 24));
}

#[test]
fn a_mist_is_put_changed_moved_and_taken_away_again() {
    let mut sky = misty(Vec::new());
    let was = sky.clone();
    let ops = [
        Op::PutMist { mist: mist("a"), at: None },
        Op::PutMist { mist: mist("b"), at: Some(0) },
        Op::Order { id: "a".into(), to: 0 },
        Op::Number { name: "a.ceiling".into(), value: 9.0.into() },
        sky_dial(&mist("a"), "a.amount", 0.25),
        Op::PutMist { mist: Mist { hidden: true, ..mist("b") }, at: None },
        Op::Remove { id: "a".into() },
    ];
    let undo: Vec<Op> = ops.iter().map(|op| sky.apply(op).unwrap_or_else(|e| panic!("{op:?}: {e}"))).collect();
    assert_eq!(sky.mist.iter().map(|m| (&*m.id, m.hidden)).collect::<Vec<_>>(), [("b", true)]);
    undo.iter().rev().for_each(|op| drop(sky.apply(op).expect("undo")));
    assert_eq!(sky, was);
    // An id is one thing's, and what is no shape is refused.
    sky.apply(&Op::PutFog { fog: Fog::everywhere("a", 0.0, 1.0, 1.0), at: None }).expect("a fog");
    assert!(sky.apply(&Op::PutMist { mist: mist("a"), at: None }).is_err());
    let line = Shape::Outline { points: vec![[0.0, 0.0], [1.0, 1.0]] };
    assert!(sky.apply(&Op::PutMist { mist: Mist { shape: line, ..mist("c") }, at: None }).is_err());
}

fn sky_dial(mist: &Mist, name: &str, to: f32) -> Op {
    let sky = misty(vec![mist.clone()]);
    sky.turn_dial(name, HOUR, Worth::Number { value: to, range: [0.0, 1.0], unit: "" }).expect("a dial")
}

#[test]
fn a_round_is_inside_its_box() {
    let round = Shape::Round { at: [10.0, 0.0], size: [8.0, 4.0], turn: 90.0 };
    assert!(round.depth([10.0, 3.5]) > 0.0 && round.depth([13.5, 0.0]) < 0.0);
    assert!(round.depth([11.9, 3.8]) < 0.0, "a corner of the box is outside");
    let frame = round.frame();
    let back = frame.place(frame.share([11.0, 2.0]));
    assert!((back[0] - 11.0).abs() < 1e-4 && (back[1] - 2.0).abs() < 1e-4);
}

#[test]
fn a_map_is_built_with_the_air_of_its_start_and_one_level_mist() {
    let mut sky = misty(vec![Mist { hidden: true, ..mist("off") }, mist("lake")]);
    sky.fog = vec![Fog::everywhere("air", 10.0, 90.0, 0.7)];
    let now = sky.at(HOUR, 0.0, None).expect("a sky");
    let (id, plane) = now.plane().expect("a mist");
    assert_eq!((id, plane.height, plane.thickest, plane.sight), ("lake", 4.0, 1.0, 10.0));
    let built = now.as_built([0.0, 0.0, 6.0]);
    assert!(built.by_depth && built.airs.len() == 1 && built.mists.len() == 1);
    // It has no sides: far from its shape there is mist lower than it.
    assert!(built.mists[0].thick_at([500.0, 0.0, 3.0], 0.0) > 0.0);
    assert_eq!(built.mists[0].thick_at([0.0, 0.0, 4.5], 0.0), 0.0);
    built.check().expect("it can be drawn");
    let rows = sky.shows();
    assert!(rows.iter().any(|r| r.part == "mist" && r.shows == Shows::Partly));
}

#[test]
fn every_preset_gives_air_and_mist_and_leaves_the_sky() {
    let ground = Ground { at: [5.0, 5.0], size: [80.0, 60.0], low: -3.0, high: 9.0 };
    for name in fogs::NAMES {
        let mut sky =
            Sky { fog: vec![Fog::everywhere("old", 1.0, 2.0, 1.0)], mist: vec![mist("older")], ..Sky::default() };
        let was = sky.clone();
        let undo: Vec<Op> = fogs::give(&sky, name, &ground)
            .expect(name)
            .iter()
            .map(|op| sky.apply(op).unwrap_or_else(|e| panic!("{name}: {e}")))
            .collect();
        assert_eq!((sky.fog.len(), sky.mist.len()), (1, 1), "{name}");
        assert_eq!((&sky.layers, &sky.sun, &sky.weather), (&was.layers, &was.sun, &was.weather), "{name}");
        veils(&sky, 6.5).check().expect(name);
        undo.iter().rev().for_each(|op| drop(sky.apply(op).expect("undo")));
        assert_eq!(sky, was, "{name}");
    }
    assert!(fogs::give(&Sky::default(), "soup", &ground).is_err());
}

#[test]
fn presets_have_pictures_that_differ() {
    let pictures: Vec<Vec<u8>> = fogs::NAMES.iter().map(|n| fogs::picture(n, 7.0, 24, 14).expect(n)).collect();
    assert!(pictures.iter().all(|p| p.len() == 24 * 14 * 4));
    for (i, a) in pictures.iter().enumerate() {
        for b in &pictures[..i] {
            let apart: u32 = a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
            assert!(apart > 24 * 14 * 9, "{} and another are the same", fogs::NAMES[i]);
        }
    }
}
