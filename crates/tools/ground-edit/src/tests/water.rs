use super::{checked, hills, level};
use crate::outline::area;
use crate::{Brush, Ground, Lake, Op, Stroke};

fn raise(g: &mut Ground, by: f32, at: [f32; 2], radius: f32) {
    checked(g, &Op::Stroke(Stroke::new(Brush::Raise { by }, vec![at], radius)));
}

/// The area inside a lake's shores, islands taken out.
fn inside(lake: &Lake) -> f64 {
    lake.shores.iter().map(|s| area(&s.iter().map(|p| p.map(f64::from)).collect::<Vec<_>>())).sum()
}

#[test]
fn a_pit_below_the_level_is_a_lake_with_its_depth() {
    let mut g = level(2);
    raise(&mut g, -4.0, [32.0, 32.0], 8.0);
    let before = g.clone();
    let change = checked(&mut g, &Op::Water { level: Some(-1.0) });
    assert!(change.blocks.is_empty(), "water is not ground");
    let lakes = g.lakes();
    let [lake] = &lakes[..] else { panic!("{} lakes", lakes.len()) };
    assert_eq!((lake.level, lake.depth, lake.shores.len(), lake.open), (-1.0, 3.0, 1, false));
    let far = |p: [f32; 2]| ((p[0] - 32.0).powi(2) + (p[1] - 32.0).powi(2)).sqrt();
    assert!(far(lake.deepest) <= 3.3);
    let radii: Vec<f32> = lake.shores[0].iter().map(|&p| far(p)).collect();
    let (least, most) = radii.iter().fold((f32::MAX, 0.0f32), |(a, b), &r| (a.min(r), b.max(r)));
    assert!(most - least < 0.1 && least > 3.2 && most < 8.0, "the shore is round: {least} to {most}");
    assert!((inside(lake) - f64::from(lake.area)).abs() < 0.01, "{} and {}", inside(lake), lake.area);
    checked(&mut g, &Op::Water { level: None });
    assert_eq!(g, before);
    assert!(g.lakes().is_empty());
}

#[test]
fn an_island_has_a_shore_of_its_own() {
    let mut g = level(2);
    raise(&mut g, -4.0, [32.0, 32.0], 12.0);
    raise(&mut g, 5.0, [32.0, 32.0], 3.0);
    let lakes = g.lakes_at(-1.0, 0.0);
    assert_eq!(lakes.len(), 1);
    let shores: Vec<f64> =
        lakes[0].shores.iter().map(|s| area(&s.iter().map(|p| p.map(f64::from)).collect::<Vec<_>>())).collect();
    assert!(shores.len() == 2 && shores[0] > 0.0 && shores[1] < 0.0, "{shores:?}");
    assert!((inside(&lakes[0]) - f64::from(lakes[0].area)).abs() < 0.01);
}

#[test]
fn separate_pits_are_separate_lakes_until_the_water_joins_them() {
    let mut g = level(2);
    raise(&mut g, -2.0, [14.0, 14.0], 6.0);
    raise(&mut g, -5.0, [44.0, 40.0], 12.0);
    // Ground at the level itself is dry.
    let lakes = g.lakes_at(0.0, 0.0);
    assert_eq!(lakes.iter().map(|l| (l.depth, l.open)).collect::<Vec<_>>(), [(5.0, false), (2.0, false)]);
    assert!(lakes[0].area > lakes[1].area);
    assert_eq!(g.lakes_at(0.0, 200.0).len(), 1, "puddles left out");
    let sea = g.lakes_at(0.5, 0.0);
    assert_eq!((sea.len(), sea[0].open, sea[0].depth), (1, true, 5.5));
    assert_eq!(sea[0].shores[0].len(), 4, "the ground's own edge: {:?}", sea[0].shores[0]);
    assert_eq!(sea[0].area, 64.0 * 64.0);
    assert!(g.lakes_at(-9.0, 0.0).is_empty());
}

#[test]
fn a_hole_under_water_is_not_water() {
    let mut g = level(2);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[32.0, 32.0]], 3.0)));
    let lakes = g.lakes_at(1.0, 0.0);
    let holes = (0..128).flat_map(|r| (0..128).map(move |c| (c, r))).filter(|&(c, r)| g.hole(c, r)).count();
    assert_eq!((lakes.len(), lakes[0].shores.len()), (1, 2));
    assert_eq!(lakes[0].area, 4096.0 - 0.25 * holes as f32);
    assert!((inside(&lakes[0]) - f64::from(lakes[0].area)).abs() < 0.01);
}

#[test]
fn every_shore_in_the_hills_closes_round_its_water() {
    let g = hills(3);
    let mut most = 0;
    for level in [-3.0, -1.5, -0.5, 0.0, 0.7, 2.0] {
        let lakes = g.lakes_at(level, 0.0);
        most = most.max(lakes.len());
        for lake in &lakes {
            assert!((inside(lake) - f64::from(lake.area)).abs() < 0.1, "{level}: {} and {}", inside(lake), lake.area);
            assert!(lake.depth > 0.0);
        }
    }
    assert!(most >= 2, "{most} lakes at most");
}

#[test]
fn a_shore_to_drag_has_few_corners_near_the_real_one() {
    let mut g = level(2);
    raise(&mut g, -4.0, [32.0, 32.0], 16.0);
    let lake = g.lakes_at(-1.0, 0.0).remove(0);
    let simple = &lake.simple(0.5)[0];
    assert!((5..=24).contains(&simple.len()) && lake.shores[0].len() > 40, "{} of {}", simple.len(), lake.shores[0].len());
    assert!(simple.iter().all(|p| lake.shores[0].contains(p)));
}
