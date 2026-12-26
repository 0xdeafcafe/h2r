use super::{checked, hills, level, middle, painted};
use crate::field::{NONE, nearest};
use crate::{Area, Brush, Change, Erode, Error, Ground, History, Join, Op, Regenerate, Run, Stroke, Style};

fn all_heights(g: &Ground) -> Vec<i32> {
    (0..g.rows()).flat_map(|r| (0..g.columns()).map(move |c| (c, r))).map(|(c, r)| g.height(c, r)).collect()
}

/// Rain or settling alone, over everything.
fn only(rain: f32, settle: f32, time: u32) -> Erode {
    Erode { rain, settle, time, soft: 0.0, ..Erode::new(Area::All) }
}

/// Both ops that run in steps, as short as they go.
fn both(area: Area) -> [Op; 2] {
    [
        Op::Erode(Erode { time: 8, ..Erode::new(area.clone()) }),
        Op::Regenerate(Regenerate::new(area, Style::Hills, 5)),
    ]
}

#[test]
fn the_nearest_is_the_nearest() {
    let size = [23, 17];
    let hits = [[3, 4], [20, 2], [9, 16], [10, 16]];
    let got = nearest(size, |p| hits.contains(&p));
    for (i, d) in got.into_iter().enumerate() {
        let far = |h: &[usize; 2]| (h[0] as i64 - (i % 23) as i64).pow(2) + (h[1] as i64 - (i / 23) as i64).pow(2);
        assert_eq!(Some(d), hits.iter().map(far).min(), "{i}");
    }
    assert!(nearest(size, |_| false).into_iter().all(|d| d == NONE));
}

#[test]
fn rain_cuts_channels_down_a_slope_and_lays_ground_below() {
    // A bank of 24 degrees with a flat above and below, hardly rough.
    let z: Vec<f32> = (0..129 * 129)
        .map(|i| {
            let (x, y) = ((i % 129) as f32 * 0.5, (i / 129) as f32 * 0.5);
            let bank = ((y - 16.0) / 32.0).clamp(0.0, 1.0) * 14.0;
            bank + 0.05 * forge_shapes::noise::fbm(3, [x / 4.0, y / 4.0, 0.0], 2)
        })
        .collect();
    let mut g = Ground::from_samples([0, 0], [2, 2], &z).expect("a bank");
    let before = g.clone();
    // How uneven the bank is along a line across it, in height units.
    let uneven = |g: &Ground| {
        let row: Vec<i32> = (20..109).map(|c| g.height(c, 64)).collect();
        row.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<i32>()
    };
    checked(&mut g, &Op::Erode(only(0.8, 0.0, 40)));
    assert!(uneven(&g) > 2 * uneven(&before), "{} from {}", uneven(&g), uneven(&before));
    let moved = |rows: std::ops::Range<usize>| -> i64 {
        rows.flat_map(|r| (20..109).map(move |c| (c, r))).map(|(c, r)| i64::from(g.height(c, r) - before.height(c, r))).sum()
    };
    assert!(moved(40..88) < 0, "the bank loses ground");
    assert!(moved(18..34) > 0, "the flat below gains it");
}

/// An even slope this steep, hardly rough, and what heavy rain made of it.
fn rained_on(degrees: f32, seed: u32) -> [Ground; 2] {
    let rise = degrees.to_radians().tan();
    let z: Vec<f32> = (0..129 * 129)
        .map(|i| {
            let (x, y) = ((i % 129) as f32 * 0.5, (i / 129) as f32 * 0.5);
            y * rise + 0.05 * forge_shapes::noise::fbm(3, [x / 4.0, y / 4.0, 0.0], 2)
        })
        .collect();
    let before = Ground::from_samples([0, 0], [2, 2], &z).expect("a slope");
    let mut after = before.clone();
    checked(&mut after, &Op::Erode(Erode { seed, ..only(0.9, 0.5, 40) }));
    [before, after]
}

#[test]
fn heavy_rain_leaves_gentle_ground_as_it_was() {
    for seed in [0, 1] {
        let [before, after] = rained_on(3.0, seed);
        let most = all_heights(&before).iter().zip(all_heights(&after)).map(|(a, b)| (a - b).abs()).max();
        assert!(most < Some(320), "seed {seed}: {most:?} height units, of 512 to a world unit");
    }
}

#[test]
fn gullies_grow_downhill_and_are_wider_than_a_sample() {
    for seed in [0, 1, 2] {
        let [before, after] = rained_on(24.0, seed);
        // The slope goes down as the rows do.
        let deepest = |r: usize| (9..120).map(|c| before.z(c, r) - after.z(c, r)).fold(0.0, f32::max);
        let (high, low) = (deepest(96), deepest(32));
        assert!(low > 1.4 && low > 1.4 * high, "seed {seed}: {low} deep low down, {high} high up");
        for r in [32, 48, 64, 80, 96] {
            let crests = (9..120).filter(|&c| {
                let z = after.height(c, r);
                z > after.height(c - 1, r) && z > after.height(c + 1, r)
            });
            // Furrows a sample or two wide would have a crest every third.
            let crests = crests.count();
            assert!((3..=18).contains(&crests), "seed {seed}: {crests} crests along row {r}");
        }
    }
}

#[test]
fn loose_slopes_settle_to_their_rest_and_lose_nothing() {
    let mut g = level(2);
    let at = middle(&g);
    let heap = Stroke { soft: 1.0, ..Stroke::new(Brush::Raise { by: 9.0 }, vec![at], 9.0) };
    checked(&mut g, &Op::Stroke(heap));
    let steepest = |g: &Ground| g.relief(at, 20.0).expect("on it").steepest;
    let (sum, steep) = (all_heights(&g).iter().map(|&h| i64::from(h)).sum::<i64>(), steepest(&g));
    assert!(steep > 53.0, "{steep}");
    checked(&mut g, &Op::Erode(only(0.0, 1.0, 120)));
    // Loose ground rests at 34 degrees, and no face is left much steeper.
    assert!(steepest(&g) < 36.0, "{} from {steep}", steepest(&g));
    let after = all_heights(&g).iter().map(|&h| i64::from(h)).sum::<i64>();
    // Each sample is rounded once.
    assert!((after - sum).abs() < 129 * 129 / 2, "{after} from {sum}");
    // What already lies flatter than its rest does not move.
    let mut low = hills(2);
    let before = all_heights(&low);
    checked(&mut low, &Op::Erode(Erode { rest: 75.0, ..only(0.0, 1.0, 10) }));
    assert_eq!(all_heights(&low), before);
}

#[test]
fn steps_add_up_to_the_op_and_one_undo() {
    let mut start = hills(2);
    painted(&mut start, &["grass"], vec![]);
    let area = Area::Circle { at: middle(&start), radius: 20.0 };
    for op in both(area) {
        let mut g = start.clone();
        let mut run = Run::new(&g, &op).expect("a run");
        assert_eq!(run.op(), None);
        let total = run.progress().1;
        for done in 1..=total {
            let before = g.clone();
            let change = run.step(&mut g).expect("a step").expect("not the last");
            assert_eq!(run.progress(), (done, total));
            assert_eq!(change.blocks, super::differing(&before, &g));
            if done == 3 || done == total {
                // Stopped here, it is this op.
                let mut whole = start.clone();
                whole.apply(&run.op().expect("something is done")).expect("in one go");
                assert!(g == whole, "after {done} of {total}: {op:?}");
            }
        }
        assert_eq!(run.op(), Some(op.clone()));
        assert_eq!(run.step(&mut g), Ok(None));
        let after = g.clone();
        let mut history = History::default();
        history.push("Ground", run.finish());
        history.undo(&mut g).expect("undo").expect("one step");
        assert!(g == start);
        history.redo(&mut g).expect("redo").expect("one step");
        assert!(g == after);
    }
}

#[test]
fn a_run_can_be_given_up_and_sees_a_changed_ground() {
    let start = hills(2);
    let area = Area::Circle { at: middle(&start), radius: 16.0 };
    for op in both(area) {
        let mut g = start.clone();
        let mut run = Run::new(&g, &op).expect("a run");
        for _ in 0..4 {
            run.step(&mut g).expect("a step");
        }
        run.clone().cancel(&mut g).expect("put back");
        assert!(g == start);
        // The ground is no longer as the fourth step left it.
        assert_eq!(run.step(&mut g), Err(Error::Stale));
        assert!(g == start);
        assert_eq!(run.step(&mut g), Ok(None));
    }
    assert!(Run::new(&start, &Op::Water { level: None }).is_err());
}

#[test]
fn locked_ground_joins_and_hand_paint_stay() {
    let mut start = hills(2);
    let [x, y] = middle(&start);
    painted(&mut start, &["grass", "track"], vec![]);
    let track = Stroke::new(Brush::Paint { material: Some(1), strength: 1.0 }, vec![[x - 20.0, y], [x + 20.0, y]], 3.0);
    checked(&mut start, &Op::Stroke(track));
    checked(&mut start, &Op::Lock { area: Area::Circle { at: [x - 14.0, y - 10.0], radius: 5.0 }, on: true });
    let outline = vec![[x + 9.0, y + 8.0, 1.0], [x + 16.0, y + 9.0, 1.5], [x + 13.0, y + 15.0, 2.0]];
    checked(&mut start, &Op::Join(Join { id: "cave".into(), outline, blend: 2.0 }));
    for op in both(Area::All) {
        let mut g = start.clone();
        let change: Change = checked(&mut g, &op);
        // New ground moves nearly every sample. Rain leaves gentle ground alone,
        // so on these hills eight steps move about a quarter, in every block.
        let least = if matches!(op, Op::Erode(_)) { 2_000 } else { 5_000 };
        assert!(change.work.samples > least, "{:?}", change.work);
        assert_eq!(change.blocks.len(), 4, "it reaches all of the ground: {op:?}");
        assert_eq!(g.strips(), start.strips(), "the join meets the ground as before: {op:?}");
        for r in 0..g.rows() {
            for c in 0..g.columns() {
                if g.locked(c, r) {
                    assert_eq!(g.height(c, r), start.height(c, r));
                }
            }
        }
        assert!((0..128 * 128).all(|i| g.hand_paint(i % 128, i / 128) == start.hand_paint(i % 128, i / 128)));
    }
}

#[test]
fn an_area_keeps_what_surrounds_it() {
    let start = hills(3);
    let at = middle(&start);
    for op in both(Area::Circle { at, radius: 14.0 }) {
        let mut g = start.clone();
        let change = checked(&mut g, &op);
        assert_eq!(change.blocks, [[1, 1]], "a circle inside one block: {op:?}");
        let name = if matches!(op, Op::Erode(_)) { "erosion" } else { "new ground" };
        for r in 0..g.rows() {
            for c in 0..g.columns() {
                let p = g.place(c, r);
                let far = ((p[0] - f64::from(at[0])).powi(2) + (p[1] - f64::from(at[1])).powi(2)).sqrt();
                let moved = (g.z(c, r) - start.z(c, r)).abs();
                assert!(far < 14.0 || moved == 0.0, "({c}, {r}) moved {moved}");
                assert!(far < 13.4 || moved < 0.3, "{name}: no step at the edge: {moved} at {far}");
            }
        }
    }
}

#[test]
fn erosion_that_cannot_be_is_refused() {
    let mut g = level(1);
    let plain = Erode::new(Area::All);
    for e in [
        Erode { rain: 0.0, settle: 0.0, ..plain.clone() },
        Erode { rain: 1.1, ..plain.clone() },
        Erode { time: 0, ..plain.clone() },
        Erode { time: 401, ..plain.clone() },
        Erode { rest: 85.0, ..plain.clone() },
        Erode { soft: f32::NAN, ..plain.clone() },
        Erode { area: Area::Circle { at: [90.0, 90.0], radius: 5.0 }, ..plain.clone() },
    ] {
        assert!(matches!(g.apply(&Op::Erode(e.clone())), Err(Error::Bad { .. })), "{e:?}");
    }
    checked(&mut g, &Op::Lock { area: Area::All, on: true });
    assert!(g.apply(&Op::Erode(plain)).is_err(), "all of it is locked");
}
