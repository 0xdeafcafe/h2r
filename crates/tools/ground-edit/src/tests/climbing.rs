use std::sync::Arc;

use forge_shapes::noise::Stream;
use sim_collision::patches::{Grid, Set, height};

use super::{hills, level, middle};
use crate::{Brush, Climber, Falloff, Ground, Op, Ramp, Side, Stroke};

/// Someone with a slope, a width and a step of this test's own.
fn who(width: f32, slope: Option<f32>, step: Option<f32>) -> Climber {
    Climber { name: "warthog".into(), width, tall: Some(1.0), slope, step }
}

fn apply(g: &mut Ground, op: Op) {
    g.apply(&op).expect("op");
}

/// A flat-topped hill 3 units high with walls, in the middle of 3 blocks.
fn mesa() -> Ground {
    let mut g = level(3);
    let mut s = Stroke::new(Brush::Raise { by: 3.0 }, vec![[48.0, 48.0]], 6.0);
    s.soft = 0.1;
    apply(&mut g, Op::Stroke(s));
    g
}

/// The mesa with a ramp 4 units wide up its west side, at 22 degrees.
fn mesa_with_ramp() -> Ground {
    let mut g = mesa();
    let path = vec![[36.0, 48.0, 0.0], [43.5, 48.0, 3.0]];
    apply(&mut g, Op::Ramp(Ramp { path, width: 4.0, soft: 0.5, side: Side::Both }));
    g
}

#[test]
fn heights_and_slopes_are_the_running_games() {
    let mut g = hills(2);
    let at = middle(&g);
    apply(&mut g, Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![at], 4.0)));
    let grids: Vec<Arc<Grid>> = g
        .block_ids()
        .map(|id| {
            let p = g.patch(id).expect("block");
            Arc::new(Grid::new(p.at, p.base, p.heights, p.holes).expect("grid"))
        })
        .collect();
    let set = Set::new().with(&grids);
    let mut random = Stream::new(5);
    let mut holes = 0;
    for _ in 0..2_000 {
        let p = [at[0] + 31.0 * random.signed(), at[1] + 31.0 * random.signed()];
        let theirs = height(&set, p[0], p[1]).expect("a patch");
        match g.at_place(p) {
            Some(ours) => {
                assert!(!theirs.hole && (ours.z - theirs.z).abs() < 1e-3, "{p:?}: {ours:?}, {theirs:?}");
                assert!((0..3).all(|k| (ours.normal[k] - theirs.normal[k]).abs() < 1e-3), "{p:?}: {ours:?}, {theirs:?}");
            }
            None => {
                assert!(theirs.hole, "{p:?}");
                holes += 1;
            }
        }
    }
    assert!(holes > 5);
    assert_eq!(g.at_place([at[0] + 40.0, at[1]]), None);
}

#[test]
fn a_ramp_reads_as_its_own_slope() {
    let mut g = level(2);
    apply(&mut g, Op::Ramp(Ramp { path: vec![[20.0, 32.0, 0.0], [30.0, 32.0, 10.0]], width: 6.0, soft: 1.0, side: Side::Both }));
    let p = g.at_place([25.2, 32.1]).expect("ground");
    assert!((p.slope - 45.0).abs() < 0.2, "{p:?}");
    assert!((p.z - 5.2).abs() < 0.01, "{p:?}");
    let [c, r] = [50, 64];
    assert_eq!(g.passable(c, r, &who(1.0, Some(46.0), None)), Some(true));
    assert_eq!(g.passable(c, r, &who(1.0, Some(40.0), None)), Some(false));
    assert_eq!(g.passable(c, r, &who(1.0, None, None)), None);
}

#[test]
fn a_hill_reads_as_its_height() {
    let mut g = level(2);
    apply(&mut g, Op::Stroke(Stroke::new(Brush::Raise { by: 3.4 }, vec![[32.0, 32.0]], 6.0)));
    let r = g.relief([32.0, 32.0], 6.0).expect("ground");
    assert!((r.highest - 3.4).abs() < 0.01 && r.lowest == 0.0, "{r:?}");
    assert!(r.highest - r.round > 3.2, "{r:?}");
    assert!(r.steepest > 30.0 && r.steepest < 70.0, "{r:?}");
    assert_eq!(g.relief([500.0, 500.0], 6.0), None);
}

#[test]
fn a_mesa_is_climbed_only_by_a_way_up_it() {
    let hog = who(1.0, Some(35.0), None);
    let at = [48.0, 48.0];
    assert_eq!(level(3).climb(at, 8.0, &hog).expect("climb").ok, Some(true));
    assert_eq!(mesa().climb(at, 8.0, &hog).expect("climb").ok, Some(false));
    assert_eq!(mesa_with_ramp().climb(at, 8.0, &hog).expect("climb").ok, Some(true));
    // Too steep for this one, and too narrow for this one.
    let weak = who(1.0, Some(15.0), None);
    assert_eq!(mesa_with_ramp().climb(at, 8.0, &weak).expect("climb").ok, Some(false));
    let wide = who(5.0, Some(35.0), None);
    assert_eq!(mesa_with_ramp().climb(at, 8.0, &wide).expect("climb").ok, Some(false));
}

#[test]
fn a_pit_is_judged_by_getting_to_its_floor() {
    let mut g = level(3);
    let mut pit = Stroke::new(Brush::CutOut { depth: 4.0 }, vec![[48.0, 48.0]], 6.0);
    pit.soft = 0.1;
    apply(&mut g, Op::Stroke(pit));
    let hog = who(1.0, Some(35.0), None);
    assert_eq!(g.climb([48.0, 48.0], 8.0, &hog).expect("climb").ok, Some(false));
}

#[test]
fn a_low_ledge_is_a_step() {
    let mut g = level(3);
    let mut ledge = Stroke::new(Brush::Raise { by: 0.4 }, vec![[48.0, 48.0]], 6.0);
    ledge.falloff = Falloff::Constant;
    apply(&mut g, Op::Stroke(ledge));
    let at = [48.0, 48.0];
    assert_eq!(g.climb(at, 8.0, &who(0.4, Some(35.0), None)).expect("climb").ok, Some(false));
    assert_eq!(g.climb(at, 8.0, &who(0.4, Some(35.0), Some(0.5))).expect("climb").ok, Some(true));
}

#[test]
fn what_is_not_known_gives_no_verdict() {
    let g = level(1);
    let c = g.climb([16.0, 16.0], 4.0, &who(1.0, None, None)).expect("climb");
    assert_eq!(c.ok, None);
    assert!(c.needs.expect("a reason").contains("steepest slope the warthog climbs"));
    let past = g.climb([500.0, 16.0], 4.0, &who(1.0, Some(30.0), None)).expect("climb");
    assert_eq!((past.ok, past.needs.as_deref()), (None, Some("ground under the brush")));
}
