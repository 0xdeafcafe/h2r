use ground_edit::Ground;

use super::{laid, river, shaped};
use crate::lay::Region;
use crate::river::{Station, dig};
use crate::{Body, Laid, Note, Shape};

/// Rough ground that goes down to the south, under 0 for its last 20 units.
fn slope() -> Ground {
    let mut ground = shaped(3, |x, y| 0.15 * (y - 20.0) + 0.3 * (x / 3.0).sin() * (y / 2.0).sin());
    ground.apply(&ground_edit::Op::Water { level: Some(0.0) }).expect("a level");
    ground
}

fn down() -> Body {
    river(&[([48.0, 90.0], 4.0), ([38.0, 50.0], 5.0), ([54.0, 4.0], 7.0)], 1.0)
}

/// `ground` with a bed dug for a river.
fn dug(mut ground: Ground, body: &Body) -> Ground {
    let Shape::River { path, deep, .. } = &body.shape else { panic!("no river") };
    for op in dig(&ground, path, *deep).expect("a bed") {
        ground.apply(&op).expect("dug");
    }
    ground
}

fn stations(laid: &Laid) -> &[Station] {
    let Region::River(course) = &laid.region else { panic!("no river") };
    &course.stations
}

#[test]
fn a_river_in_its_bed_runs_down_to_the_sea() {
    let ground = dug(slope(), &down());
    let pools = laid(&ground, vec![down()]);
    let laid = pools.get("river-1").expect("the river");
    assert!(laid.notes.is_empty(), "{:?}", laid.notes);
    let all = stations(laid);
    assert!(all.len() > 60, "{}", all.len());
    for w in all.windows(2) {
        assert!(w[1].z <= w[0].z + 1e-9, "uphill at {:?}", w[1].at);
    }
    for s in all {
        let wet = pools.at(&ground, s.at.map(|v| v as f32)).unwrap_or_else(|| panic!("dry at {:?}", s.at));
        assert!(wet.depth > 0.4 && wet.depth < 2.5, "{} deep at {:?}", wet.depth, s.at);
    }
    // It stops where the sea is as high.
    let last = all[all.len() - 1];
    assert!(last.z.abs() < 0.2 && last.at[1] > 8.0, "{} at {:?}", last.z, last.at);
}

#[test]
fn a_bed_is_only_dug_and_a_river_without_one_says_its_banks_are_low() {
    let (before, after) = (slope(), dug(slope(), &down()));
    for r in 0..before.rows() {
        for c in 0..before.columns() {
            assert!(after.height(c, r) <= before.height(c, r));
        }
    }
    let pools = laid(&before, vec![down()]);
    let notes = &pools.get("river-1").expect("the river").notes;
    let Some(Note::LowBank { places, most }) = notes.first() else { panic!("{notes:?}") };
    assert!(!places.is_empty() && *most > 0.5, "{notes:?}");
}

#[test]
fn a_river_stands_behind_a_hump_until_it_is_over_it() {
    // A wall 2 high across level ground.
    let ground = shaped(2, |_, y| 2.0 * (1.0 - (y - 32.0).abs() / 6.0).max(0.0));
    let pools = laid(&ground, vec![river(&[([32.0, 60.0], 4.0), ([32.0, 4.0], 4.0)], 1.0)]);
    let z = |y: f32| pools.at(&ground, [32.0, y]).expect("wet").z;
    assert!((z(55.0) - 3.0).abs() < 0.3 && (z(40.0) - 3.0).abs() < 0.3, "{} behind it", z(55.0));
    assert!((z(8.0) - 1.0).abs() < 0.05, "{} below it", z(8.0));
}

#[test]
fn a_river_is_faster_where_it_is_narrow_and_in_the_middle() {
    let ground = shaped(2, |_, _| 0.0);
    let pools = laid(&ground, vec![river(&[([32.0, 60.0], 8.0), ([32.0, 32.0], 3.0), ([32.0, 4.0], 8.0)], 1.0)]);
    let speed = |x: f32, y: f32| {
        let flow = pools.at(&ground, [x, y]).expect("wet").flow;
        (flow[0].hypot(flow[1]), flow[1])
    };
    let (wide, south) = speed(32.0, 58.0);
    assert!(south < 0.0, "it runs the way it was drawn");
    assert!(speed(32.0, 32.0).0 > 1.8 * wide);
    assert!(speed(35.0, 58.0).0 < 0.8 * wide);
}

#[test]
fn a_bend_tighter_than_the_river_is_told() {
    let ground = shaped(2, |_, _| 0.0);
    let hairpin = [([20.0, 50.0], 26.0), ([32.0, 20.0], 26.0), ([36.0, 50.0], 26.0)];
    let pools = laid(&ground, vec![river(&hairpin, 1.0)]);
    assert!(pools.all[0].notes.iter().any(|n| matches!(n, Note::TightBend { .. })), "{:?}", pools.all[0].notes);
}
