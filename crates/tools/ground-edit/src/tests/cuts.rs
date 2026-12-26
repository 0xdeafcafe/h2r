use super::{checked, hills, level, middle};
use crate::{Area, Brush, Error, Extrude, Level, Mirror, Op, Slice, Stamp, Stroke, Symmetry};

#[test]
fn a_slice_moves_one_side_and_leaves_the_other() {
    let mut g = hills(2);
    let before = g.clone();
    let [x, y] = middle(&g);
    let slice = Slice { line: [[x, y - 5.0], [x, y + 5.0]], by: 3.0, wall: 0.5, reach: None };
    let change = checked(&mut g, &Op::Slice(slice));
    for r in 0..g.rows() {
        for c in 0..g.columns() {
            let by = if c < 64 { 3 * 512 } else { 0 };
            assert_eq!(g.height(c, r), before.height(c, r) + by, "({c}, {r})");
        }
    }
    assert_eq!(change.blocks, [[0, 0], [0, 1]], "the blocks past the line are not sent");
}

#[test]
fn a_slice_with_a_reach_eases_back() {
    let mut g = level(2);
    let slice = Slice { line: [[32.0, 16.0], [32.0, 48.0]], by: -4.0, wall: 1.0, reach: Some(12.0) };
    checked(&mut g, &Op::Slice(slice));
    assert!(g.z(62, 64) < -3.5, "{}", g.z(62, 64));
    assert_eq!((g.z(64, 64), g.z(66, 64), g.z(40, 64)), (0.0, 0.0, 0.0));
    assert_eq!(g.z(60, 4), 0.0, "past the end of the line");
}

fn square(by: f32, flat: bool) -> Extrude {
    let outline = vec![[-10.0, 86.0], [10.0, 86.0], [10.0, 106.0], [-10.0, 106.0]];
    Extrude { outline, by, wall: 0.5, flat }
}

#[test]
fn pulling_an_area_up_keeps_its_shape_and_stands_it_on_walls() {
    // `hills(2)` runs from (-32, 64) to (32, 128).
    let mut g = hills(2);
    let before = g.clone();
    checked(&mut g, &Op::Extrude(square(2.5, false)));
    let inside = |c: usize, r: usize| (44..=84).contains(&c) && (44..=84).contains(&r);
    for r in 0..g.rows() {
        for c in 0..g.columns() {
            let by = if inside(c, r) { 1_280 } else { 0 };
            assert_eq!(g.height(c, r), before.height(c, r) + by, "({c}, {r})");
        }
    }
    let mut turned = before;
    let mut back = square(2.5, false);
    back.outline.reverse();
    checked(&mut turned, &Op::Extrude(back));
    assert_eq!(turned, g, "either way round");
}

#[test]
fn a_flat_pull_is_level_past_the_furthest_ground() {
    let before = hills(2);
    let heights = || (44..=84).flat_map(|r| (44..=84).map(move |c| (c, r))).map(|(c, r)| before.height(c, r));
    let (mut up, mut down) = (before.clone(), before.clone());
    checked(&mut up, &Op::Extrude(square(1.0, true)));
    checked(&mut down, &Op::Extrude(square(-1.0, true)));
    for (c, r) in [(44, 44), (64, 64), (84, 70)] {
        assert_eq!(up.height(c, r), heights().max().expect("samples") + 512);
        assert_eq!(down.height(c, r), heights().min().expect("samples") - 512);
    }
}

#[test]
fn locked_ground_does_not_move() {
    let mut g = hills(2);
    let at = middle(&g);
    let area = Area::Circle { at, radius: 4.0 };
    let change = checked(&mut g, &Op::Lock { area: area.clone(), on: true });
    assert!(change.blocks.is_empty() && !change.edit.is_empty());
    let before = g.clone();
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Raise { by: 3.0 }, vec![at], 10.0)));
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![at], 7.0)));
    checked(&mut g, &Op::Slice(Slice { line: [[0.0, 0.0], [1.0, 0.0]], by: 2.0, wall: 0.5, reach: None }));
    for r in 56..=72usize {
        for c in 56..=72usize {
            let far = c.abs_diff(64).pow(2) + r.abs_diff(64).pow(2);
            if far <= 64 {
                assert!(g.locked(c, r) && g.height(c, r) == before.height(c, r), "({c}, {r})");
            }
        }
    }
    assert!(!g.hole(64, 64) && !g.hole(71, 64) && g.hole(75, 64));
    assert_ne!(g.height(74, 64), before.height(74, 64));
    checked(&mut g, &Op::Lock { area: Area::All, on: false });
    let change = checked(&mut g, &Op::Stroke(Stroke::new(Brush::Raise { by: 3.0 }, vec![at], 4.0)));
    assert!(change.work.samples > 100);
}

#[test]
fn what_cannot_be_cut_is_refused() {
    let mut g = level(1);
    let slice = |line| Op::Slice(Slice { line, by: 1.0, wall: 0.5, reach: None });
    let pull = |outline| Op::Extrude(Extrude { outline, by: 1.0, wall: 0.5, flat: false });
    for op in [
        slice([[4.0, 4.0], [4.0, 4.0]]),
        slice([[f32::NAN, 4.0], [4.0, 4.0]]),
        pull(vec![[1.0, 1.0], [2.0, 2.0]]),
        // Between the samples.
        pull(vec![[1.1, 1.1], [1.4, 1.1], [1.4, 1.4]]),
    ] {
        assert!(matches!(g.apply(&op), Err(Error::Bad { .. })), "{op:?}");
    }
}

#[test]
fn these_ops_read_back_from_their_own_json() {
    let mut stamp = Stamp::new(Area::Circle { at: [1.0, 2.0], radius: 8.0 }, [20.0, 2.0], 2.0);
    stamp.level = Level::Same;
    for op in [
        Op::Stamp(stamp),
        Op::Mirror(Mirror { line: [[0.0, 0.0], [0.0, 9.0]], symmetry: Symmetry::HalfTurn, seam: 8.0 }),
        Op::Slice(Slice { line: [[0.0, 0.0], [0.0, 9.0]], by: 2.0, wall: 0.5, reach: Some(4.5) }),
        Op::Extrude(square(2.0, true)),
        Op::Lock { area: Area::All, on: true },
        Op::Water { level: Some(1.25) },
        Op::Unjoin { id: "cave".into() },
    ] {
        let text = serde_json::to_string(&op).expect("write");
        assert_eq!(serde_json::from_str::<Op>(&text).expect("read"), op, "{text}");
    }
}
