//! The air's two ramps, mist, and the presets.

use key_curves::{Curve, Key, Keyed};

use super::{keyed, near, plain};
use crate::fogs::{self, Ground};
use crate::mist::{Plan, SIDE, STEPS, grain};
use crate::{Beyond, Fog, Op, Plane, Ramp, Ramps, Shape, Sky, Tint, Vec3, Veil, Veils};

const HOUR: f32 = 12.0;

/// A mist 20 across round the middle of the map, whole and still.
fn mist() -> Veil {
    Veil {
        size: [20.0; 2],
        floor: 0.0,
        ceiling: 4.0,
        top: 0.0,
        colour: [0.5; 3],
        most: 1.0,
        ..Plane { sight: 10.0, ..Plane::over(0.0) }.veil()
    }
}

fn over(mist: Veil) -> Veils {
    Veils { mists: vec![mist], ..Veils::default() }
}

fn torn(size: f32, speed: f32) -> Veil {
    Veil { torn: 1.0, repeats: [4.0 * size, 1.5 * size], begins: [0.3, 0.7, 0.1], blown: [speed, 0.0], ..mist() }
}

fn veils(sky: &Sky, hour: f32) -> Veils {
    sky.at(hour, 0.0, None).expect("a sky").veils()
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
fn a_panel_gives_fog_its_ramps_and_only_what_changed_takes_a_key() {
    let mut fog = Fog::everywhere("air", 10.0, 100.0, 0.5);
    fog.full = Keyed::Curve(Curve::new(vec![Key::new(6.0, 40.0), Key::new(18.0, 100.0)]).unwrap());
    let sky = [0.2, 0.3, 0.4];
    let was = fog.ramps_at(6.0, sky);
    assert_eq!(was.near.map(|n| (n.colour, n.full)), Some((sky, 40.0)));
    assert_eq!(fog.with_ramps(6.0, sky, &was).unwrap(), fog, "nothing changed");

    let near = Ramp { full: 60.0, colour: [0.5; 3], ..was.near.unwrap() };
    let beyond = Ramp { starts: 90.0, full: 400.0, thickest: 0.9, colour: [0.1; 3] };
    let next = fog.with_ramps(6.0, sky, &Ramps { near: Some(near), beyond: Some(beyond) }).unwrap();
    assert_eq!(next.full.curve().unwrap().keys().len(), 2, "the key at that hour");
    assert_eq!((next.full.at(6.0), next.full.at(18.0)), (60.0, 100.0));
    assert!(next.starts.curve().is_none() && next.thickest == fog.thickest);
    assert_eq!(next.ramps_at(6.0, sky), Ramps { near: Some(near), beyond: Some(beyond) });
    let one = next.with_ramps(12.0, sky, &Ramps { near: next.ramps_at(12.0, sky).near, beyond: None }).unwrap();
    assert!(one.beyond.is_none());
    assert!(fog.with_ramps(6.0, sky, &Ramps::default()).is_err());
}

#[test]
fn the_two_ramps_say_how_far_one_sees_and_stretch_with_it() {
    let near = Ramp { colour: [0.5; 3], starts: 0.0, full: 100.0, thickest: 1.0 };
    let ramps = Ramps { near: Some(near), beyond: None };
    let was = ramps.sight().unwrap();
    assert!((was.far - 90.0).abs() < 1e-2);
    assert!((ramps.stretched(45.0 / was.far).sight().unwrap().far - 45.0).abs() < 0.05);
    assert!(Ramps::default().sight().is_none());
}

#[test]
fn mist_hides_what_is_behind_it_and_nothing_beside_it() {
    let veils = over(mist());
    let hides = |a: Vec3, b: Vec3| veils.between(a, b, 0.0).1;
    // Through ten units of it, one sees one part in 20.
    assert!((hides([0.0, 0.0, 2.0], [10.0, 0.0, 2.0]) - 0.9502).abs() < 1e-3);
    // From outside, only what of the line is in it counts.
    let across = hides([-60.0, 0.0, 2.0], [60.0, 0.0, 2.0]);
    assert!((across - (1.0 - (-6.0f32).exp())).abs() < 1e-3, "{across}");
    assert_eq!(hides([-60.0, 0.0, 5.0], [60.0, 0.0, 5.0]), 0.0);
    assert_eq!(hides([-60.0, 11.0, 2.0], [60.0, 11.0, 2.0]), 0.0);
    assert!(near(veils.between([0.0, 0.0, 2.0], [9.0, 0.0, 2.0], 0.0).0, [0.5; 3], 1e-3));
}

#[test]
fn mist_thins_out_at_its_sides_and_its_top() {
    // It comes in over a quarter of its box.
    let plan = Plan::of(|share| share.iter().map(|s| (0.5 - (s - 0.5).abs()) * 4.0).fold(1.0, f32::min));
    let soft = Veil { top: 1.0, plan, ..mist() };
    let at = |x: f32, z: f32| soft.thick_at([x, 0.0, z], 0.0);
    let whole = at(0.0, 0.01);
    assert!((whole - 0.3).abs() < 1e-3);
    assert!((at(7.5, 0.01) / whole - 0.5).abs() < 0.06, "half of it halfway in: {}", at(7.5, 0.01));
    assert!((at(0.0, 2.0) / whole - 0.5).abs() < 1e-2);
    assert!(at(9.9, 0.01) < 0.03 && at(0.0, 3.9) < 0.01);
    assert_eq!(Plan::of(|_| 1.0), Plan::whole());
}

#[test]
fn patches_leave_gaps_drift_and_keep_their_mean() {
    let one = torn(3.0, 2.0);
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
fn a_round_is_inside_its_box() {
    let round = Shape::Round { at: [10.0, 0.0], size: [8.0, 4.0], turn: 90.0 };
    assert!(round.depth([10.0, 3.5]) > 0.0 && round.depth([13.5, 0.0]) < 0.0);
    assert!(round.depth([11.9, 3.8]) < 0.0, "a corner of the box is outside");
    let frame = round.frame();
    let back = frame.place(frame.share([11.0, 2.0]));
    assert!((back[0] - 11.0).abs() < 1e-4 && (back[1] - 2.0).abs() < 1e-4);
}

#[test]
fn a_map_is_built_with_the_air_of_its_start() {
    let sky = Sky { fog: vec![Fog::everywhere("air", 10.0, 90.0, 0.7)], ..plain([0.5; 3]) };
    let built = sky.at(HOUR, 0.0, None).expect("a sky").as_built([0.0, 0.0, 6.0]);
    assert!(built.by_depth && built.airs.len() == 1 && built.mists.is_empty());
}

/// The mist reaches the ground and has the same thickness across the level.
#[test]
fn a_level_mist_lies_under_its_height_and_thins_out_upwards() {
    let plane = Plane { height: 3.0, deep: 2.0, sight: 10.0, ..Plane::over(0.0) };
    plane.check().expect("a mist");
    let veil = plane.veil();
    let at = |x: f32, z: f32| veil.thick_at([x, 0.0, z], 0.0);
    assert_eq!(at(0.0, 3.1), 0.0);
    assert!(at(0.0, 2.6) < 0.1 && (at(0.0, 2.0) - 0.15).abs() < 0.01 && (at(0.0, 0.5) - 0.3).abs() < 0.01);
    assert!((at(5000.0, 0.5) - at(0.0, 0.5)).abs() < 1e-4 && at(0.0, -300.0) > 0.29);
    let veils = Veils { mists: vec![veil], air_is_drawn: true, ..Veils::default() };
    veils.check().expect("it can be drawn");
    // What it hides goes no further than its thickness.
    assert!((veils.between([0.0, 0.0, 1.0], [900.0, 0.0, 1.0], 0.0).1 - 0.85).abs() < 1e-3);
    assert!(Plane { colour: [1.4, 0.0, 0.0], ..plane.clone() }.check().is_err(), "the game holds no more than white");
    assert!(Plane { deep: 0.0, ..plane }.check().is_err());
}

/// A level that draws its own air has it only before the mist.
#[test]
fn air_that_is_drawn_already_is_not_drawn_twice() {
    let sky = Sky { fog: vec![Fog::everywhere("air", 0.0, 10.0, 0.5)], ..plain([0.5; 3]) };
    let mut veils = Veils { air_is_drawn: true, ..veils(&sky, HOUR) };
    assert_eq!(veils.between([0.0; 3], [50.0, 0.0, 0.0], 0.0).1, 0.0);
    veils.mists = vec![Plane { colour: [1.0, 0.0, 0.0], ..Plane::over(1.0) }.veil()];
    let (colour, _) = veils.between([0.0; 3], [50.0, 0.0, 0.0], 0.0);
    assert!(colour[2] > 0.1 && colour[0] > colour[2], "the air lies over it: {colour:?}");
}

#[test]
fn every_preset_gives_air_and_mist_and_leaves_the_sky() {
    let ground = Ground { low: -3.0, high: 9.0 };
    for name in fogs::NAMES {
        let mut sky = Sky { fog: vec![Fog::everywhere("old", 1.0, 2.0, 1.0)], ..Sky::default() };
        let was = sky.clone();
        let ops = fogs::give(&sky, name).expect(name);
        let undo: Vec<Op> = ops.iter().map(|op| sky.apply(op).unwrap_or_else(|e| panic!("{name}: {e}"))).collect();
        assert_eq!(sky.fog, [fogs::air(name).expect(name)], "{name}");
        assert_eq!((&sky.layers, &sky.sun, &sky.weather), (&was.layers, &was.sun, &was.weather), "{name}");
        veils(&sky, 6.5).check().expect(name);
        undo.iter().rev().for_each(|op| drop(sky.apply(op).expect("undo")));
        assert_eq!(sky, was, "{name}");
        let plane = fogs::plane(name, &ground).expect(name);
        plane.check().expect(name);
        assert!(plane.height > ground.low && plane.thickest > 0.5, "{name} is there at its best hour");
        let day = fogs::mist(name, &ground).expect(name);
        assert_eq!((day.thickest, day.deep, day.sheets), (plane.thickest, plane.deep, plane.sheets), "{name}");
        assert_eq!(day.amount.is_keyed(), ["dawn mist", "marsh", "dust"].contains(&name), "{name}");
    }
    assert!(fogs::give(&Sky::default(), "soup").is_err());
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

/// A view is given where the noise begins as a share of its table, so an
/// hour of drift loses nothing, and the patches do not jump as it comes round.
#[test]
fn patches_go_by_without_a_jump() {
    let veils = over(torn(4.0, 2.0));
    assert!(veils.moves() && !Veils::default().moves());
    let m = &veils.mists[0];
    let mut last = m.begun(0.0);
    for k in 1..2000 {
        let begun = m.begun(k as f32 * 0.05);
        assert!(begun.iter().all(|v| (0.0..=1.0).contains(v)));
        for (a, b) in begun.iter().zip(last) {
            let gone = (a - b).abs();
            assert!(gone.min(1.0 - gone) < 0.05, "{begun:?} after {last:?}");
        }
        last = begun;
    }
}

#[test]
fn colours_by_height_are_read_evenly() {
    let keys = [(2.0, [1.0, 0.0, 0.0, 1.0]), (10.0, [0.0, 0.0, 1.0, 0.0])];
    let curve = key_curves::Curve::new(keys.map(|(at, v)| key_curves::Key::new(at, v)).to_vec()).expect("keys");
    let air = Fog { heights: Some(key_curves::Keyed::Curve(curve)), ..Fog::everywhere("a", 0.0, 9.0, 1.0) };
    let stands = &veils(&Sky { fog: vec![air], ..plain([0.5; 3]) }, HOUR).airs[0];
    let ([lo, hi], read) = stands.by_height::<3>().expect("heights");
    assert_eq!((lo, hi, read[0], read[2]), (2.0, 10.0, keys[0].1, keys[1].1));
    assert!((read[1][0] - 0.5).abs() < 1e-3);
}

#[test]
fn fog_gives_back_as_much_of_the_light_as_it_takes() {
    let sky = [0.2, 0.3, 0.4];
    let half = Fog { takes: keyed(&[(6.0, 0.5), (18.0, 1.0)]), ..Fog::everywhere("air", 10.0, 100.0, 0.5) };
    assert_eq!(half.ramps_at(6.0, sky).near.unwrap().colour, [0.1, 0.15, 0.2]);
    assert_eq!(half.ramps_at(18.0, sky).near.unwrap().colour, sky);
    // A panel changes the colour one sees.
    let near = Ramp { colour: [0.25; 3], ..half.ramps_at(6.0, sky).near.unwrap() };
    let to = Ramps { near: Some(near), beyond: None };
    let next = half.with_ramps(6.0, sky, &to).unwrap();
    assert_eq!((next.ramps_at(6.0, sky), &next.takes), (to, &half.takes));
    assert_eq!(next.colour, Tint::Own([0.5; 3].into()));
    let plain = serde_json::to_string(&Fog::everywhere("air", 10.0, 100.0, 0.5)).unwrap();
    assert!(!plain.contains("takes"), "what takes all of it is written as before: {plain}");
}
