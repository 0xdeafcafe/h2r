use super::{checked, hills, level, middle, painted};
use crate::rules::angle;
use crate::{Brush, By, Error, Ground, Op, Paint, Repaint, Rule, Stroke, When};

fn when(by: By, from: Option<f32>, to: Option<f32>, soft: f32) -> When {
    When { by, from, to, soft }
}

/// The second of two materials, laid by one test.
fn by_rule(g: &mut Ground, test: When) {
    painted(g, &["a", "b"], vec![Rule::new(1, vec![test])]);
}

/// A plane of 2 x 2 blocks rising to the east at so many degrees.
fn plane(degrees: f32) -> Ground {
    let rise = degrees.to_radians().tan() * 0.5;
    let z: Vec<f32> = (0..129 * 129).map(|i| (i % 129) as f32 * rise).collect();
    Ground::from_samples([0, 0], [2, 2], &z).expect("a plane")
}

fn raise(by: f32, at: [f32; 2], radius: f32) -> Op {
    Op::Stroke(Stroke::new(Brush::Raise { by }, vec![at], radius))
}

#[test]
fn an_angle_is_right_without_the_machines_own_tangent() {
    for k in 0..2_000 {
        let t = (f64::from(k) * 0.01).powi(3);
        assert!((angle(t) - t.atan().to_degrees()).abs() < 1e-9, "{t}");
    }
}

#[test]
fn slope_paints_from_its_limit_up() {
    for (degrees, painted_b) in [(0.0, 0), (41.0, 0), (43.0, 255), (60.0, 255)] {
        let mut g = plane(degrees);
        by_rule(&mut g, when(By::Slope, Some(42.0), None, 0.0));
        assert_eq!(g.weights(50, 50)[1], painted_b, "{degrees} degrees");
    }
    // Half way at the limit, and none or all half the edge either side.
    for (degrees, lo, hi) in [(36.5, 0, 2), (42.0, 122, 133), (47.5, 253, 255)] {
        let mut g = plane(degrees);
        by_rule(&mut g, when(By::Slope, Some(42.0), None, 10.0));
        let b = g.weights(50, 50)[1];
        assert!((lo..=hi).contains(&b), "{b} at {degrees} degrees");
    }
}

#[test]
fn height_and_facing_paint_where_they_say() {
    let mut g = plane(20.0);
    by_rule(&mut g, when(By::Height, Some(4.0), Some(12.0), 0.0));
    for c in 0..128 {
        let z = (g.z(c, 40) + g.z(c + 1, 40)) / 2.0;
        assert_eq!(g.weights(c, 40)[1] == 255, (4.0..=12.0).contains(&z), "height {z}");
    }
    // It rises to the east, so it faces west.
    for (toward, b) in [([-1.0, 0.0], 255), ([-3.0, 3.0], 255), ([1.0, 0.0], 0), ([0.0, 1.0], 0)] {
        by_rule(&mut g, when(By::Facing { toward }, None, Some(50.0), 0.0));
        assert_eq!(g.weights(50, 50)[1], b, "{toward:?}");
    }
    let mut flat = level(1);
    by_rule(&mut flat, when(By::Facing { toward: [1.0, 0.0] }, None, Some(180.0), 0.0));
    assert_eq!(flat.weights(9, 9)[1], 0, "level ground faces no way");
}

#[test]
fn hollows_and_ridges_are_told_apart_and_slopes_are_neither() {
    let mut g = level(2);
    checked(&mut g, &raise(3.0, [16.0, 32.0], 5.0));
    checked(&mut g, &raise(-3.0, [48.0, 32.0], 5.0));
    let curve = By::Curve { reach: 3.0 };
    by_rule(&mut g, when(curve, None, Some(-0.5), 0.0));
    assert_eq!([32, 96, 64].map(|c| g.weights(c, 64)[1]), [0, 255, 0], "hollow");
    by_rule(&mut g, when(curve, Some(0.5), None, 0.0));
    assert_eq!([32, 96, 64].map(|c| g.weights(c, 64)[1]), [255, 0, 0], "ridge");
    let mut slope = plane(35.0);
    by_rule(&mut slope, when(curve, Some(-0.02), Some(0.02), 0.0));
    assert!((0..128).all(|c| slope.weights(c, 64)[1] == 255), "a plain slope, up to the ground's edge");
}

#[test]
fn water_is_measured_from_its_edge() {
    let mut g = level(3);
    let within = 3.0;
    by_rule(&mut g, when(By::Water, None, Some(within), 0.0));
    assert_eq!(g.weights(96, 96)[1], 0, "there is no water yet");
    // Two pools over the edges of the blocks.
    checked(&mut g, &raise(-3.0, [32.0, 40.0], 6.0));
    checked(&mut g, &raise(-3.0, [60.0, 62.0], 4.0));
    checked(&mut g, &Op::Water { level: Some(-1.0) });
    let wet: Vec<[i64; 2]> = (0..192 * 192)
        .map(|i| [i % 192, i / 192])
        .filter(|&[c, r]| [[0, 0], [1, 0], [0, 1], [1, 1]].iter().map(|[x, y]| g.height(c + x, r + y)).sum::<i32>() < -4 * 512)
        .map(|c| c.map(|v| v as i64))
        .collect();
    assert!(wet.len() > 100, "{}", wet.len());
    let mut painted_b = 0;
    for r in 0..192i64 {
        for c in 0..192i64 {
            let near = wet.iter().map(|w| (w[0] - c).pow(2) + (w[1] - r).pow(2)).min().expect("water");
            let far = if near == 0 { 0.0 } else { (near as f64).sqrt() * 0.5 - 0.25 };
            let b = g.weights(c as usize, r as usize)[1];
            assert_eq!(b == 255, far <= f64::from(within), "({c}, {r}) is {far} from water");
            painted_b += usize::from(b == 255);
        }
    }
    assert!(painted_b > wet.len());
    // Without water again, no beach.
    checked(&mut g, &Op::Water { level: None });
    assert_eq!(g.weights(64, 80)[1], 0);
}

#[test]
fn water_that_rises_repaints_only_its_shores() {
    let mut g = level(5);
    checked(&mut g, &raise(-6.0, [48.0, 48.0], 8.0));
    checked(&mut g, &raise(-6.0, [112.0, 112.0], 8.0));
    painted(&mut g, &["grass", "sand"], vec![Rule::new(1, vec![when(By::Water, None, Some(2.0), 1.0)])]);
    checked(&mut g, &Op::Water { level: Some(-4.0) });
    let rises = checked(&mut g, &Op::Water { level: Some(-3.0) });
    assert_eq!(rises.blocks, [[1, 1], [3, 3]]);
    assert!(rises.work.painted <= 2 * 2 * 64 * 64, "{:?}", rises.work);
    // Over the brim it is everywhere, and gone again it is nowhere.
    assert_eq!(checked(&mut g, &Op::Water { level: Some(0.5) }).blocks.len(), 25);
    assert_eq!(checked(&mut g, &Op::Water { level: Some(-3.0) }).blocks.len(), 25);
}

#[test]
fn the_shore_follows_what_is_dug_and_filled() {
    let mut g = hills(3);
    let [x, y] = middle(&g);
    checked(&mut g, &Op::Water { level: Some(-1.5) });
    let shore = Rule::new(1, vec![when(By::Water, None, Some(4.0), 2.0)]);
    painted(&mut g, &["grass", "sand"], vec![shore]);
    // `checked` compares each with the whole ground worked out anew.
    for (by, at) in [(-8.0, [x, y]), (9.0, [x + 3.0, y]), (-4.0, [x - 31.0, y + 12.0]), (6.0, [x - 30.0, y - 20.0])] {
        checked(&mut g, &raise(by, at, 5.0));
    }
}

#[test]
fn noise_breaks_up_and_a_seed_is_itself() {
    let share = |seed: u32| {
        let mut g = level(2);
        by_rule(&mut g, when(By::Noise { scale: 6.0, seed }, Some(0.0), None, 0.2));
        (0..128 * 128).map(|i| g.weights(i % 128, i / 128)[1]).collect::<Vec<_>>()
    };
    let (a, b) = (share(1), share(2));
    assert!(a != b && a == share(1));
    let mean = a.iter().map(|&v| u32::from(v)).sum::<u32>() / a.len() as u32;
    assert!((60..200).contains(&mean), "{mean}");
}

#[test]
fn a_ragged_edge_wanders_only_where_it_is_soft() {
    let mut clean = plane(20.0);
    let mut rule = Rule::new(1, vec![when(By::Height, Some(10.0), None, 6.0)]);
    painted(&mut clean, &["a", "b"], vec![rule.clone()]);
    rule.ragged = 1.0;
    let mut ragged = clean.clone();
    painted(&mut ragged, &["a", "b"], vec![rule]);
    let mut moved = 0;
    for i in 0..128 * 128 {
        let (a, b) = (clean.weights(i % 128, i / 128)[1], ragged.weights(i % 128, i / 128)[1]);
        if a == 0 || a == 255 {
            assert!(a.abs_diff(b) <= 2, "cell {i}: {a}, {b}");
        }
        moved += usize::from(a.abs_diff(b) > 20);
    }
    assert!(moved > 200, "{moved}");
}

#[test]
fn later_rules_paint_over_earlier_ones_by_their_strength() {
    let mut g = level(1);
    let all = |material: usize, strength: f32| Rule { strength, ..Rule::new(material, vec![]) };
    painted(&mut g, &["a", "b", "c"], vec![all(1, 1.0), all(2, 0.25)]);
    assert_eq!(g.weights(7, 7), [0, 191, 64, 0]);
    painted(&mut g, &["a", "b", "c"], vec![all(2, 0.25), all(1, 1.0)]);
    assert_eq!(g.weights(7, 7), [0, 255, 0, 0]);
    let off = Rule { on: false, ..all(1, 1.0) };
    painted(&mut g, &["a", "b", "c"], vec![all(2, 0.25), off]);
    assert_eq!(g.weights(7, 7), [191, 0, 64, 0]);
    // Every test of a rule has to hold.
    let both = vec![when(By::Slope, None, Some(5.0), 0.0), when(By::Height, Some(1.0), None, 0.0)];
    painted(&mut g, &["a", "b"], vec![Rule::new(1, both)]);
    assert_eq!(g.weights(7, 7), [255, 0, 0, 0]);
    checked(&mut g, &Op::Slice(crate::Slice { line: [[0.0, -9.0], [32.0, -9.0]], by: 2.0, wall: 0.5, reach: None }));
    assert_eq!(g.weights(7, 7), [0, 255, 0, 0]);
}

/// One of each kind of rule.
fn every_rule() -> Vec<Rule> {
    vec![
        Rule::new(1, vec![when(By::Curve { reach: 2.0 }, None, Some(-0.2), 0.2)]),
        Rule { ragged: 0.5, ..Rule::new(1, vec![when(By::Water, None, Some(3.0), 2.0)]) },
        Rule { strength: 0.5, ..Rule::new(3, vec![when(By::Noise { scale: 8.0, seed: 4 }, Some(0.1), None, 0.3)]) },
        Rule::new(3, vec![when(By::Facing { toward: [0.0, 1.0] }, None, Some(60.0), 20.0)]),
        Rule::new(2, vec![when(By::Slope, Some(38.0), None, 8.0), when(By::Height, Some(-5.0), None, 1.0)]),
    ]
}

#[test]
fn a_sculpting_stroke_repaints_only_round_itself() {
    let mut g = level(5);
    let mut rules = every_rule();
    painted(&mut g, &["a", "b", "c", "d"], rules.clone());
    // No water: the brush's own 24 cells, and 4 more each way for the curve.
    let change = checked(&mut g, &raise(4.0, [48.0, 48.0], 6.0));
    assert_eq!(change.blocks, [[1, 1]]);
    assert!(change.work.painted <= 34 * 34, "{:?}", change.work);
    // With water, the land as far from it as the rule looks, as well.
    checked(&mut g, &Op::Water { level: Some(-1.0) });
    let change = checked(&mut g, &raise(-6.0, [112.0, 48.0], 6.0));
    assert_eq!(change.blocks, [[3, 1]]);
    assert!(change.work.painted <= 2 * 64 * 64, "{:?}", change.work);
    // Rules that are off cost nothing.
    rules.iter_mut().for_each(|r| r.on = false);
    painted(&mut g, &["a", "b", "c", "d"], rules);
    assert_eq!(checked(&mut g, &raise(1.0, [80.0, 80.0], 6.0)).work.painted, 0);
}

#[test]
fn rules_follow_every_change_of_shape() {
    let mut g = hills(3);
    let [x, y] = middle(&g);
    painted(&mut g, &["a", "b", "c", "d"], every_rule());
    // `checked` compares each with the whole ground worked out anew, and
    // with the blocks that differ.
    checked(&mut g, &Op::Water { level: Some(-1.0) });
    checked(&mut g, &raise(7.0, [x - 14.0, y + 15.0], 9.0));
    let across = vec![[x - 30.0, y - 30.0], [x + 30.0, y + 25.0]];
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Smooth { amount: 1.0 }, across, 5.0)));
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[x, y]], 4.0)));
    checked(&mut g, &raise(-9.0, [x + 45.0, y - 44.0], 8.0));
    checked(&mut g, &Op::Water { level: Some(0.5) });
}

#[test]
fn rules_that_cannot_be_are_refused() {
    let mut g = level(1);
    for test in [
        when(By::Slope, Some(91.0), None, 0.0),
        when(By::Slope, Some(40.0), Some(30.0), 0.0),
        when(By::Slope, Some(40.0), None, -1.0),
        when(By::Height, Some(f32::NAN), None, 0.0),
        when(By::Facing { toward: [0.0, 0.0] }, None, Some(40.0), 0.0),
        when(By::Water, None, Some(65.0), 0.0),
        when(By::Curve { reach: 0.1 }, None, Some(0.0), 0.0),
        when(By::Noise { scale: 0.0, seed: 0 }, Some(0.0), None, 0.0),
    ] {
        let paint = Paint { rules: vec![Rule::new(0, vec![test.clone()])], ..Paint::default() };
        let refused = g.apply(&Op::Paint(Repaint { paint, swap: vec![] }));
        assert!(matches!(refused, Err(Error::Bad { .. })), "{test:?}");
    }
    let many = Rule::new(0, vec![when(By::Slope, None, None, 0.0); 9]);
    let paint = Paint { rules: vec![many], ..Paint::default() };
    assert!(g.apply(&Op::Paint(Repaint { paint, swap: vec![] })).is_err());
}
