//! What a built level takes of a ground: its file, its paint in pairs, and
//! what it sees of the sky and the sun.

use super::{hills, level, painted};
use crate::blend::{Tones, settle};
use crate::{Area, Brush, Budget, Fill, Ground, Look, Op, Recipe, Step, Stroke};

fn fill(at: [f32; 2], radius: f32, material: usize) -> Op {
    Op::Fill(Fill { area: Area::Circle { at, radius }, soft: 0.0, material: Some(material), strength: 1.0 })
}

#[test]
fn a_file_makes_the_ground_its_steps_made() {
    let raise = Op::Stroke(Stroke::new(Brush::Raise { by: 4.0 }, vec![[40.0, 40.0]], 12.0));
    let recipe = Recipe { at: [0, 0], blocks: [2, 3], z: 1.5, steps: vec![Step::new("Raise", vec![raise.clone()])], pools: Vec::new() };
    let recipe = recipe.dressed(Look::GrassAndRock).unwrap();
    let mut by_hand = Ground::flat([0, 0], [2, 3], 1.5).unwrap();
    by_hand.apply(&raise).unwrap();
    by_hand.apply(&recipe.steps[1].ops[0]).unwrap();
    assert_eq!(recipe.make().unwrap(), by_hand);
    assert!(by_hand.paint().materials.iter().all(|m| m.name.starts_with(crate::materials::PREFIX)));
    let text = recipe.text().unwrap();
    assert_eq!(text.lines().count(), 1 + 2 + 1, "a step to a line");
    assert_eq!(Recipe::parse(&text).unwrap(), recipe);

    let mut wrong = recipe;
    wrong.steps[0].ops[0] = fill([40.0, 40.0], 4.0, 9);
    let why = wrong.make().unwrap_err().to_string();
    assert!(why.contains("step 1 (Raise)"), "{why}");
}

#[test]
fn steps_added_one_by_one_are_each_done_once() {
    let mut recipe = Recipe { at: [0, 0], blocks: [2, 2], z: 0.0, steps: Vec::new(), pools: Vec::new() };
    let mut ground = recipe.bare().unwrap();
    let mut done = 0;
    for i in 0..6 {
        let raise = Op::Stroke(Stroke::new(Brush::Raise { by: 1.0 + i as f32 }, vec![[10.0 + 8.0 * i as f32, 30.0]], 9.0));
        recipe.steps.push(Step::new("Raise", vec![raise]));
        done += recipe.go_on(&mut ground, i).unwrap();
    }
    assert_eq!(done, 6, "an op for each step, not one for each step before it");
    assert_eq!(ground, recipe.make().unwrap());
}

#[test]
fn a_triangle_takes_the_two_materials_that_matter_on_it() {
    let mut g = level(1);
    painted(&mut g, &["grass", "dirt", "rock"], vec![]);
    g.apply(&fill([8.0, 8.0], 6.0, 2)).unwrap();
    let built = g.triangles_keeping(&Budget::default(), &g.meetings()).unwrap();
    let pairs = g.pairs(&built.blocks[0]);
    assert_eq!(pairs.len(), built.blocks[0].triangles.len());
    // Both of the block's two triangles have some of the rock's circle.
    assert!(pairs.iter().all(|p| *p == [0, 2]), "{pairs:?}");
    let (used, of) = settle(&pairs);
    assert_eq!((used, of.iter().max()), (vec![[0, 2]], Some(&0)));
}

#[test]
fn a_material_alone_goes_with_a_pair_it_is_in() {
    let (used, of) = settle(&[[1, 1], [0, 1], [2, 2], [0, 1], [0, 0]]);
    assert_eq!(used, [[0, 1], [2, 2]]);
    assert_eq!(of, [0, 0, 1, 0, 0]);
}

#[test]
fn triangles_are_small_where_three_materials_meet() {
    let mut g = level(1);
    painted(&mut g, &["grass", "dirt", "rock"], vec![]);
    assert!(g.meetings().is_empty(), "one material meets nothing");
    // Rock over the edge of a round of dirt: three meet at two places.
    g.apply(&fill([16.0, 16.0], 8.0, 1)).unwrap();
    g.apply(&fill([24.0, 16.0], 5.0, 2)).unwrap();
    let meetings = g.meetings();
    // Hard paint meets at one sample each, wherever that is among the cells.
    let at: Vec<[usize; 2]> = meetings.iter().map(|m| [m % g.columns(), m / g.columns()]).collect();
    assert_eq!(at, [[45, 22], [45, 42]]);
    let built = g.triangles_keeping(&Budget::default(), &meetings).unwrap();
    let corners: std::collections::HashSet<usize> =
        built.blocks[0].samples.iter().map(|[c, r]| r * g.columns() + c).collect();
    assert!(meetings.iter().all(|m| corners.contains(m)));
    assert!(built.count() > g.triangles(&Budget::default()).unwrap().count());
    // Asking for more than there is room for is no error.
    let few = g.triangles_keeping(&Budget { triangles: 8, ..Budget::default() }, &meetings).unwrap();
    assert!(few.count() <= 8);
}

#[test]
fn a_pair_s_picture_says_where_each_shows() {
    let mut g = level(2);
    painted(&mut g, &["grass", "dirt", "rock"], vec![]);
    g.apply(&fill([32.0, 32.0], 12.0, 2)).unwrap();
    let grey = Some(Tones([[0.5; 3]; 2]));
    let over = g.overs(&[[0, 2]], &[grey; 3]).remove(0);
    assert_eq!((over.width, over.height), (512, 512));
    let texel = |x: f32, y: f32| {
        let at = ((y * 8.0) as usize * 512 + (x * 8.0) as usize) * 4;
        <[u8; 4]>::try_from(&over.rgba[at..at + 4]).unwrap()
    };
    assert_eq!((texel(32.0, 32.0)[3], texel(4.0, 4.0)[3]), (255, 0));
    // The edge wanders, but no further than the paint is mixed.
    assert_eq!((texel(32.0, 20.0 - 1.5)[3], texel(32.0, 20.0 + 1.5)[3]), (0, 255));
    let colour = over.rgba.chunks_exact(4).map(|p| p[1]);
    let (low, high) = (colour.clone().min().unwrap(), colour.max().unwrap());
    assert!(low >= 112 && high <= 144 && high - low > 6, "{low} to {high}");
    // Alone, there is nothing to choose.
    assert!(g.overs(&[[0, 0]], &[grey; 3])[0].rgba.chunks_exact(4).all(|p| p[3] == 0));
    assert_eq!(g.repeats(16.0), [4, 4]);
}

/// A triangle is drawn with two materials, and the one beside it may have
/// another two: no edge between them shows when each has the colour of all
/// that lies there.
#[test]
fn every_pair_s_picture_has_the_colour_of_all_that_lies_there() {
    let mut g = level(1);
    painted(&mut g, &["grass", "dirt", "rock"], vec![]);
    let half = |at, material| {
        Op::Fill(Fill { area: Area::Circle { at, radius: 8.0 }, soft: 8.0, material: Some(material), strength: 0.8 })
    };
    g.apply(&half([14.0, 16.0], 1)).unwrap();
    g.apply(&half([20.0, 16.0], 2)).unwrap();
    g.apply(&fill([26.0, 26.0], 4.0, 2)).unwrap();
    let [grass, dirt, rock] = [[0.2, 0.6, 0.2], [0.6, 0.3, 0.2], [0.5; 3]].map(|c| Some(Tones([c; 2])));
    let overs = g.overs(&[[0, 1], [0, 2], [1, 2]], &[grass, dirt, rock]);
    let colour = |over: usize| overs[over].rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>();
    assert!(colour(0) == colour(1) && colour(0) == colour(2));
    let texel = |over: usize, x: f32, y: f32| {
        let at = ((y * 8.0) as usize * 256 + (x * 8.0) as usize) * 4;
        <[u8; 4]>::try_from(&overs[over].rgba[at..at + 4]).unwrap()
    };
    // The middle of the rock looks like rock, also where a triangle has none.
    let [r, g, b, half] = texel(0, 26.0, 26.0);
    assert!([r, g, b].iter().all(|v| (105..=150).contains(v)), "{r} {g} {b} is no rock");
    assert_eq!(half, 128, "and its grain is half of either's");
    assert_eq!((texel(1, 26.0, 26.0)[3], texel(1, 2.0, 2.0)[3]), (255, 0));
}

#[test]
fn a_material_no_picture_was_read_for_has_no_part_in_the_colour() {
    let mut g = level(1);
    painted(&mut g, &["grass", "dirt"], vec![]);
    g.apply(&fill([16.0, 16.0], 6.0, 1)).unwrap();
    let over = g.overs(&[[0, 0]], &[Some(Tones([[0.0, 0.5, 0.0]; 2])), None]).remove(0);
    assert!(over.rgba.chunks_exact(4).all(|p| p[0] == 0 && p[1] > 100 && p[2] == 0));
}

#[test]
fn ground_is_darker_where_water_was() {
    let mut g = level(1);
    painted(&mut g, &["grass"], vec![]);
    let first = |g: &Ground| f32::from(g.overs(&[[0, 0]], &[Some(Tones([[0.5; 3]; 2]))])[0].rgba[1]);
    let dry = first(&g);
    g.apply(&Op::Water { level: Some(1.0) }).unwrap();
    assert!(first(&g) < dry * 0.8);
}

#[test]
fn open_ground_sees_all_the_sky_and_the_sun() {
    let g = level(1);
    let seen = g.seen([0.6, 0.0, 0.8], 9, 5);
    assert_eq!(seen.len(), 45);
    for s in seen {
        assert_eq!((s.z, s.normal, s.sky, s.sun), (0.0, [0.0, 0.0, 1.0], 1.0, 1.0));
    }
    assert!(g.seen([1.0, 0.0, 0.0], 2, 2).iter().all(|s| s.sun == 0.0), "a sun that is down lights nothing");
}

#[test]
fn a_hill_throws_its_shadow_away_from_the_sun() {
    let mut g = level(2);
    g.apply(&Op::Stroke(Stroke::new(Brush::Raise { by: 8.0 }, vec![[32.0, 32.0]], 8.0))).unwrap();
    // The sun is low over +x.
    let seen = g.seen([0.9, 0.0, 0.43589], 129, 129);
    let at = |x: usize, y: usize| seen[y * 2 * 129 + x * 2];
    assert!((at(32, 32).z - 8.0).abs() < 0.01);
    assert_eq!(at(20, 32).sun, 0.0, "behind the hill");
    assert_eq!((at(48, 32).sun, at(20, 60).sun), (1.0, 1.0), "before it and beside it");
    assert!(at(27, 32).normal[0] < -0.3, "its far side leans away");
    // Its foot sees less of the sky than open ground does.
    assert!(at(41, 32).sky < 0.98 && at(60, 60).sky > at(41, 32).sky, "{} {}", at(41, 32).sky, at(60, 60).sky);
}

#[test]
fn what_is_seen_does_not_jump_from_place_to_place() {
    let g = hills(2);
    let seen = g.seen([0.5, 0.5, std::f32::consts::FRAC_1_SQRT_2], 129, 129);
    for (i, s) in seen.iter().enumerate() {
        assert!((0.0..=1.0).contains(&s.sun) && (0.25..=1.0).contains(&s.sky));
        if i % 129 > 0 {
            assert!((s.sky - seen[i - 1].sky).abs() < 0.2, "place {i}");
        }
    }
}

/// A new level's look is laid without making its ground, and comes out as it
/// does on the ground made.
#[test]
fn a_look_from_the_steps_is_the_look_on_the_ground() {
    let steps = |ops: Vec<Op>| Recipe {
        at: [0, 0],
        blocks: [2, 2],
        z: 0.0,
        steps: vec![Step::new("Steps", ops)],
        pools: Vec::new(),
    };
    let raise = || Op::Stroke(Stroke::new(Brush::Raise { by: 4.0 }, vec![[40.0, 40.0]], 12.0));
    let snow = Look::Snow.dress(&level(2), &Look::Snow.offers()).unwrap().paint;
    let wider = crate::Resize { at: [0, 0], blocks: [3, 2] };
    let by_hand = vec![raise(), Op::Paint(snow), fill([40.0, 40.0], 4.0, 1), Op::Resize(wider)];
    for ops in [Vec::new(), vec![raise()], by_hand] {
        let bare = steps(ops);
        for look in Look::ALL {
            let mut ground = bare.make().unwrap();
            let on_it = Op::Paint(look.dress(&ground, &look.offers()).unwrap().paint);
            ground.apply(&on_it).unwrap();
            let dressed = bare.clone().dressed(look).unwrap();
            assert_eq!(dressed.steps.last().unwrap().ops, [on_it], "{look:?}");
            assert_eq!(dressed.make().unwrap(), ground, "{look:?}");
        }
    }
}
