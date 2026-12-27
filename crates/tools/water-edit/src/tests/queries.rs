use ground_edit::{Climber, Ground, Op as GroundOp};

use super::{body, bowls, laid, lake, river, shaped};
use crate::{How, Rect, Shape, Thing, Wader, Waters};

/// A trench across the map, its sides at 20 degrees, with up to 2 of water.
fn trench() -> Ground {
    let mut ground = shaped(2, |_, y| 1.0 - 3.0 * (1.0 - (y - 32.0).abs() / 8.0).max(0.0));
    ground.apply(&GroundOp::Water { level: Some(0.0) }).expect("a level");
    ground
}

/// What it climbs and fords is these tests' own: a Warthog's is not known.
fn car(slope: Option<f32>, ford: Option<f32>) -> Wader {
    Wader { who: Climber { name: "car".into(), width: 2.0, tall: None, slope, step: None }, ford }
}

#[test]
fn things_are_dry_wading_or_under() {
    let ground = trench();
    let pools = Waters::default().lay(&ground).expect("laid");
    let thing = |name: &str, y: f32, z: f32, tall: f32| Thing { name: name.into(), at: [20.0, y, z], tall };
    let sunk = pools.sunk(
        &ground,
        &[
            thing("flag", 10.0, 1.0, 1.0),
            thing("tree", 32.0, -2.0, 5.0),
            thing("crate", 32.0, -2.0, 0.5),
            thing("bridge", 32.0, 0.5, 0.2),
        ],
    );
    let how: Vec<(How, f32)> = sunk.iter().map(|s| (s.how, s.depth)).collect();
    assert_eq!(how, [(How::Dry, 0.0), (How::Wades, 2.0), (How::Under, 2.0), (How::Dry, 0.0)]);
}

#[test]
fn a_body_says_how_large_and_deep_it_is_and_who_is_under_it() {
    let ground = bowls();
    let pools = laid(&ground, vec![lake([20.0, 32.0], 1.0)]);
    let extent = pools.all[0].extent(&ground);
    // 7.07 from its middle to its shore.
    assert!(extent.size.iter().all(|s| (s - 14.0).abs() < 1.0), "{extent:?}");
    assert!((extent.area - 157.0).abs() < 8.0, "{extent:?}");
    assert_eq!((extent.depth, extent.deepest), (3.0, [20.0, 32.0]));
    assert_eq!(pools.over(&ground, [20.0, 32.0, 0.5]).map(|l| l.id.as_str()), Some("lake-1"));
    assert!(pools.over(&ground, [20.0, 32.0, 1.5]).is_none());
    let outline = Shape::Outline { points: vec![[-20.0, 0.0], [-10.0, 0.0], [-10.0, 5.0], [-20.0, 5.0]], z: 0.0 };
    let off = laid(&ground, vec![body("pool", outline)]).all[0].extent(&ground);
    assert_eq!((off.size, off.depth, off.area), ([10.0, 5.0], 4.0, 50.0));
}

#[test]
fn the_ground_is_told_where_the_bodies_are_and_not_of_its_own_level() {
    let mut ground = bowls();
    ground.apply(&GroundOp::Water { level: Some(-2.5) }).expect("water");
    let pools = laid(&ground, vec![lake([20.0, 32.0], 1.0)]);
    let stands = pools.stands(&ground);
    assert!(stands.iter().all(|s| s[2] == 512), "the lake's alone: {stands:?}");
    let cells: i32 = stands.iter().map(|s| s[1]).sum();
    let area = pools.get("lake-1").expect("the lake").extent(&ground).area;
    assert!((cells as f32 / 4.0 - area).abs() < area * 0.15, "{cells} cells, {area} square units");
    assert!(ground.set_pools(&stands).is_ok());
    assert!(Waters::default().lay(&ground).expect("laid").stands(&ground).is_empty());
    // A river is as high at each place as it runs there.
    let slope = shaped(2, |x, _| 8.0 - x / 8.0);
    let runs = laid(&slope, vec![river(&[([4.0, 32.0], 4.0), ([60.0, 32.0], 4.0)], 0.5)]).stands(&slope);
    let (most, least) = runs.iter().fold((i32::MIN, i32::MAX), |(a, b), s| (a.max(s[2]), b.min(s[2])));
    assert!(most - least > 5 * 512, "{least} to {most}");
}

#[test]
fn a_ford_is_judged_only_when_it_is_known() {
    let ground = trench();
    let pools = Waters::default().lay(&ground).expect("laid");
    let at = |ford: Option<f32>, y: f32| pools.ford(&ground, [20.0, y], &car(None, ford));
    assert_eq!((at(Some(1.0), 32.0).ok, at(Some(3.0), 32.0).ok), (Some(false), Some(true)));
    assert_eq!(at(None, 10.0).ok, Some(true), "dry ground needs no ford");
    let unknown = at(None, 32.0);
    assert_eq!(unknown.ok, None);
    assert_eq!(unknown.needs.as_deref(), Some("how deep the car fords"));
}

#[test]
fn water_cuts_the_map_for_who_cannot_ford_it() {
    let ground = trench();
    let pools = Waters::default().lay(&ground).expect("laid");
    let parts = |who: Wader| pools.parts(&ground, &who, 50.0).expect("parts");
    let shallow = parts(car(Some(25.0), Some(0.5)));
    assert_eq!((shallow.parts.len(), shallow.cut), (2, Some(true)), "{shallow:?}");
    assert!(shallow.parts.iter().all(|p| p.area > 1_000.0), "{shallow:?}");
    let deep = parts(car(Some(25.0), Some(3.0)));
    assert_eq!((deep.parts.len(), deep.cut), (1, Some(false)));
    // The sides stop this one; water has no part in that.
    let weak = parts(car(Some(10.0), Some(3.0)));
    assert_eq!(weak.cut, Some(false), "{weak:?}");
    assert!(weak.parts.len() >= 2);
    for (who, needs) in
        [(car(None, Some(1.0)), "the steepest slope the car climbs"), (car(Some(25.0), None), "how deep the car fords")]
    {
        let unknown = parts(who);
        assert_eq!((unknown.cut, unknown.needs.as_deref()), (None, Some(needs)));
    }
}

/// Whether two rectangles share more than an edge.
fn over(a: &Rect, b: &Rect) -> bool {
    (0..2).all(|k| a.rect[k] < b.rect[k + 2] && b.rect[k] < a.rect[k + 2])
}

fn holds(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.rect[0] && x <= r.rect[2] && y >= r.rect[1] && y <= r.rect[3]
}

#[test]
fn the_games_rectangles_show_the_water_and_no_more() {
    let mut ground = bowls();
    ground.apply(&GroundOp::Water { level: Some(-2.5) }).expect("a level");
    let points = vec![[4.0, 4.0], [20.0, 4.0], [4.0, 20.0]];
    let square = Shape::Rectangle { at: [50.0, 10.0], size: [8.0, 4.0], turn: 90.0, z: 6.0 };
    let pools = laid(
        &ground,
        vec![
            lake([20.0, 32.0], 1.0),
            body("three", Shape::Outline { points, z: 5.0 }),
            body("pool", square),
            river(&[([8.0, 60.0], 2.0), ([50.0, 60.0], 2.0)], 1.0),
        ],
    );
    let rects = |id: &str, most: usize| pools.get(id).expect(id).rects(&ground, most);
    assert_eq!(rects("level", 1).expect("one"), [Rect { rect: [0.0, 0.0, 64.0, 64.0], height: -2.5 }]);
    assert_eq!(rects("pool", 1).expect("one"), [Rect { rect: [48.0, 6.0, 52.0, 14.0], height: 6.0 }]);
    // The bank hides the corners of one rectangle over the lake.
    let lake = rects("lake-1", 64).expect("some");
    assert_eq!(lake.len(), 1);
    assert!(holds(&lake[0], 20.0, 32.0) && holds(&lake[0], 14.0, 32.0) && !holds(&lake[0], 46.0, 32.0), "{lake:?}");
    // Nothing hides those of a triangle in the open.
    let three = rects("three", 64).expect("some");
    for (i, a) in three.iter().enumerate() {
        assert!(three[..i].iter().all(|b| !over(a, b)), "{a:?} lies over another");
    }
    for (x, y, there) in
        [(5.0, 5.0, true), (11.0, 11.0, true), (18.0, 4.5, true), (15.0, 15.0, false), (30.0, 5.0, false)]
    {
        assert_eq!(three.iter().any(|r| holds(r, x, y)), there, "({x}, {y})");
    }
    assert!(rects("three", 4).is_err(), "it takes more than four");
    assert!(rects("river-1", 64).is_err(), "it runs downhill");
}
