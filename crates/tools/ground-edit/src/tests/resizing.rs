use super::caves::{planned, ridge, PLAN};
use super::joins::mouth;
use super::{hills, level, middle, painted, sound};
use crate::{Area, Brush, Change, Edit, Fill, Ground, History, Lost, Op, Recipe, Regenerate, Resize, Step, Stroke, Style};

/// Another size, and what every op owes: undone and done again to the bit,
/// the same again on the same ground, all of the new sheet named, and the
/// paint sound.
fn resized(g: &mut Ground, at: [i32; 2], blocks: [usize; 2]) -> Change {
    let (before, op) = (g.clone(), Op::Resize(Resize { at, blocks }));
    let change = g.apply(&op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    assert_eq!((g.at(), g.blocks()), (at, blocks));
    assert!(change.edit.resizes() && change.edit.moves_ground());
    assert_eq!(change.blocks, g.block_ids().collect::<Vec<_>>(), "every block is another");
    sound(g);
    let after = g.clone();
    let back = g.replay(&change.edit.inverse()).expect("undo");
    assert_eq!(*g, before, "undo gives back the ground");
    assert_eq!(back.blocks, before.block_ids().collect::<Vec<_>>());
    g.replay(&change.edit).expect("redo");
    assert_eq!(*g, after, "redo repeats it");
    let mut again = before;
    assert_eq!(again.apply(&op).expect("again"), change, "the same op does the same");
    change
}

/// Checks that every sample and cell both sheets have is the same on both.
fn assert_kept(a: &Ground, b: &Ground) {
    let by = [0, 1].map(|k| i64::from(a.at()[k] - b.at()[k]) * 64);
    let on = |c: usize, r: usize, [w, h]: [usize; 2]| {
        let (c, r) = (c as i64 + by[0], r as i64 + by[1]);
        (c >= 0 && r >= 0 && c < w as i64 && r < h as i64).then_some([c as usize, r as usize])
    };
    let mut shared = 0;
    for r in 0..a.rows() {
        for c in 0..a.columns() {
            if let Some([x, y]) = on(c, r, [b.columns(), b.rows()]) {
                assert_eq!((a.height(c, r), a.locked(c, r)), (b.height(x, y), b.locked(x, y)), "sample {c}, {r}");
                shared += 1;
            }
            if c < a.cells()[0] && r < a.cells()[1] {
                if let Some([x, y]) = on(c, r, b.cells()) {
                    assert_eq!((a.hole(c, r), a.hand_paint(c, r)), (b.hole(x, y), b.hand_paint(x, y)), "cell {c}, {r}");
                }
            }
        }
    }
    assert!(shared > 0, "they share some ground");
}

#[test]
fn a_larger_sheet_keeps_the_ground_there_is_to_the_bit() {
    let mut g = hills(2);
    painted(&mut g, &["grass", "sand"], vec![]);
    let [x, y] = middle(&g);
    for op in [
        Op::Fill(Fill { area: Area::Circle { at: [x, y], radius: 6.0 }, soft: 0.0, material: Some(1), strength: 1.0 }),
        Op::Lock { area: Area::Circle { at: [x + 8.0, y], radius: 4.0 }, on: true },
        Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[x - 9.0, y]], 2.0)),
        Op::Water { level: Some(-3.0) },
    ] {
        g.apply(&op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    }
    let before = g.clone();
    resized(&mut g, [-2, 1], [4, 5]);
    assert_kept(&before, &g);
    assert_eq!((g.water(), g.paint()), (before.water(), before.paint()));
    // And smaller again, it is the ground it was.
    resized(&mut g, before.at(), before.blocks());
    assert_eq!(g, before);
}

#[test]
fn new_land_goes_on_from_the_edge_and_evens_out() {
    let mut flat = level(1);
    resized(&mut flat, [-1, -1], [3, 3]);
    assert_eq!(flat, Ground::flat([-1, -1], [3, 3], 0.0).unwrap(), "level ground stays level");
    let mut g = hills(2);
    let old = g.clone();
    resized(&mut g, [-2, 1], [4, 4]);
    // No step anywhere the old sheet had none.
    let steepest = |g: &Ground| {
        let across = (0..g.rows()).flat_map(|r| (1..g.columns()).map(move |c| (g.z(c, r) - g.z(c - 1, r)).abs()));
        let up = (1..g.rows()).flat_map(|r| (0..g.columns()).map(move |c| (g.z(c, r) - g.z(c, r - 1)).abs()));
        across.chain(up).fold(0.0f32, f32::max)
    };
    assert!(steepest(&g) <= steepest(&old) * 2.0 + 0.1, "{} and {}", steepest(&g), steepest(&old));
    // The outer edge is gentler than the ground it came from.
    let edge = |g: &Ground| (1..g.columns()).map(|c| (g.z(c, 0) - g.z(c - 1, 0)).abs()).fold(0.0f32, f32::max);
    assert!(edge(&g) < edge(&old), "{} and {}", edge(&g), edge(&old));
}

#[test]
fn a_smaller_sheet_says_which_caves_and_buildings_go() {
    let mut g = ridge();
    let cave = planned(&g, PLAN, &[[48.0, 26.0], [48.0, 44.0]]);
    g.apply(&Op::Cave(cave)).expect("a cave");
    g.apply(&Op::Join(mouth("hut", [80.0, 12.0], 0.0))).expect("a hut");
    let before = g.clone();
    let lost = |at, blocks| Resize { at, blocks }.lost(&before);
    assert_eq!(lost([0, 0], [4, 3]), Ok(Lost::default()), "a larger one loses nothing");
    let without = Lost { blocks: 3, caves: vec![], joins: vec!["hut".into()] };
    assert_eq!(lost([0, 0], [2, 3]), Ok(without), "the hut is on the east column");
    let without = Lost { blocks: 6, caves: vec!["den".into()], joins: vec![] };
    assert_eq!(lost([2, 0], [1, 3]), Ok(without), "the cave's mouths do not count as buildings");
    resized(&mut g, [2, 0], [1, 3]);
    assert_eq!((g.caves().len(), g.joins().len()), (0, 1));
    assert!(lost([3, 0], [2, 3]).is_err(), "nothing would be left");
    assert!(lost([0, 0], [17, 16]).is_err(), "more than a sheet holds");
    assert!(lost([0, 0], [0, 3]).is_err());
}

#[test]
fn a_step_across_a_resize_is_one_step_of_undo() {
    let mut g = hills(2);
    let start = g.clone();
    let [x, y] = middle(&g);
    let raise = |by: f32, at: [f32; 2]| Op::Stroke(Stroke::new(Brush::Raise { by }, vec![at], 5.0));
    let mut whole = Edit::default();
    for op in [
        raise(2.0, [x, y]),
        Op::Resize(Resize { at: [-1, 2], blocks: [3, 2] }),
        raise(1.0, [x + 40.0, y]),
        Op::Resize(Resize { at: [-1, 2], blocks: [3, 3] }),
        raise(-1.0, [x, y + 40.0]),
    ] {
        whole = whole.then(&g.apply(&op).unwrap_or_else(|e| panic!("{op:?}: {e}")).edit);
    }
    let end = g.clone();
    g.replay(&whole.inverse()).expect("undo");
    assert_eq!(g, start);
    g.replay(&whole).expect("redo");
    assert_eq!(g, end);
    assert!(g.replay(&whole).is_err(), "not on another ground");
    assert_eq!(g, end);
    assert!(whole.then(&whole.inverse()).is_empty(), "there and back is nothing");
}

#[test]
fn undo_steps_over_a_resize() {
    let mut g = hills(2);
    let start = g.clone();
    let mut history = History::default();
    let edit = g.apply(&Op::Resize(Resize { at: [-1, 1], blocks: [2, 3] })).unwrap().edit;
    history.push("Larger ground", edit);
    let larger = g.clone();
    history.undo(&mut g).expect("undo");
    assert_eq!(g, start);
    history.redo(&mut g).expect("redo");
    assert_eq!(g, larger);
}

#[test]
fn water_stays_where_it_is() {
    let mut g = level(1);
    g.set_pools(&[[64 + 3, 5, 256]]).unwrap();
    resized(&mut g, [-1, 0], [2, 1]);
    assert_eq!(g.stands(), [[128 + 64 + 3, 5, 256]]);
    // Water put there since is not lost when the size is undone.
    let edit = g.apply(&Op::Resize(Resize { at: [0, 0], blocks: [1, 1] })).unwrap().edit;
    assert_eq!(g.stands(), [[64 + 3, 5, 256]]);
    g.set_pools(&[[0, 2, 100]]).unwrap();
    g.replay(&edit.inverse()).unwrap();
    assert_eq!(g.stands(), [[64, 2, 100]]);
}

#[test]
fn paint_by_hand_fades_out_unless_the_whole_edge_has_it() {
    let paint = |area| {
        let mut g = level(1);
        painted(&mut g, &["grass", "sand"], vec![]);
        g.apply(&Op::Fill(Fill { area, soft: 0.0, material: Some(1), strength: 1.0 })).expect("a fill");
        resized(&mut g, [0, 0], [2, 1]);
        g
    };
    let all = paint(Area::All);
    assert!((0..128).all(|c| all.weights(c, 30)[1] == 255));
    let some = paint(Area::Circle { at: [32.0, 16.0], radius: 6.0 });
    assert_eq!(some.weights(62, 32)[1], 255);
    assert!(some.weights(66, 32)[1] > 200, "it goes on past the old edge");
    assert_eq!(some.weights(100, 32)[1], 0, "and not far");
}

#[test]
fn hills_go_on_as_hills() {
    let land = |style, seed| Step::new("New ground", vec![Op::Regenerate(Regenerate::new(Area::All, style, seed))]);
    for style in Style::ALL {
        let mut recipe = Recipe { at: [0, 0], blocks: [2, 2], z: 1.0, steps: vec![land(style, 5)], pools: vec![] };
        let old = recipe.make().expect("made");
        let to = Resize { at: [0, 0], blocks: [4, 2] };
        let ops = recipe.resized(to);
        let [Op::Resize(first), Op::Regenerate(more)] = &ops[..] else { panic!("{ops:?}") };
        assert_eq!((*first, more.style, more.seed), (to, style, 5));
        assert_eq!(more.laid_on, Some([[0.0, 0.0], [64.0, 64.0]]));
        assert_eq!(more.area, Area::Outside { from: [0.0, 0.0], to: [64.0, 64.0] });
        recipe.steps.push(Step::new("Larger ground", ops));
        assert_eq!(Recipe::parse(&recipe.text().unwrap()).unwrap(), recipe);
        let g = recipe.make().expect("larger");
        assert_kept(&old, &g);
        let new = |g: &Ground| -> Vec<f32> { (0..g.rows()).flat_map(|r| (160..g.columns()).map(move |c| (c, r))).map(|(c, r)| g.z(c, r)).collect() };
        let mut bare = old.clone();
        bare.apply(&Op::Resize(to)).expect("no more than larger");
        assert!(new(&bare) != new(&g), "{style:?}: there is land past the edge");
        let (lo, hi) = new(&g).into_iter().fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z)));
        assert!(style != Style::Hills || hi - lo > 2.0, "the hills past the edge rise {}", hi - lo);
        // Larger once more, it still goes on from the first.
        let ops = recipe.resized(Resize { at: [0, 0], blocks: [4, 3] });
        let [_, Op::Regenerate(more)] = &ops[..] else { panic!("{ops:?}") };
        assert_eq!(more.laid_on, Some([[0.0, 0.0], [64.0, 64.0]]));
        assert_eq!(more.area, Area::Outside { from: [0.0, 0.0], to: [128.0, 64.0] });
        assert_eq!(recipe.resized(Resize { at: [0, 0], blocks: [1, 2] }).len(), 1, "a smaller one makes no land");
    }
}

#[test]
fn ground_never_made_anew_goes_on_as_it_is() {
    let steps = vec![Step::new("Hill", vec![Op::Stroke(Stroke::new(Brush::Raise { by: 2.0 }, vec![[16.0, 16.0]], 6.0))])];
    let recipe = Recipe { at: [0, 0], blocks: [1, 1], z: 0.0, steps, pools: vec![] };
    let to = Resize { at: [0, 0], blocks: [2, 1] };
    assert_eq!(recipe.resized(to), [Op::Resize(to)]);
}

#[test]
fn everything_past_a_box_has_an_inside_and_a_size() {
    let area = |from, to| Area::Outside { from, to };
    let shape = area([0.0, 0.0], [32.0, 32.0]).shape().expect("a box");
    let depth = |p| shape.depth(p);
    assert_eq!((depth([16.0, 30.0]), depth([35.0, 10.0]), depth([35.0, 36.0])), (-2.0, 3.0, 5.0));
    assert!(area([0.0, 0.0], [0.0, 4.0]).shape().is_err());
    // All of the sheet is inside the box: there is nothing to make.
    let mut g = level(1);
    let all = Regenerate::new(area([-1.0, -1.0], [33.0, 33.0]), Style::Hills, 1);
    assert!(g.apply(&Op::Regenerate(all)).is_err());
    assert_eq!(g, level(1));
}
