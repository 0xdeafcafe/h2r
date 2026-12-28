use super::{checked, hills, level, middle, painted};
use crate::{
    Area, Brush, By, Drag, Error, Fill, Ground, History, Level, Material, Mirror, Op, Paint, Repaint, Rule, Stamp, Stroke,
    Symmetry, When,
};

fn dab(material: Option<usize>, strength: f32, at: [f32; 2], radius: f32, soft: f32) -> Stroke {
    Stroke { soft, ..Stroke::new(Brush::Paint { material, strength }, vec![at], radius) }
}

/// Rock wherever it is steeper than 30 degrees.
fn steep_rock() -> Rule {
    Rule::new(1, vec![When { by: By::Slope, from: Some(30.0), to: None, soft: 6.0 }])
}

#[test]
fn a_new_ground_is_the_games_plain_material() {
    let g = level(2);
    let patch = g.patch([1, 0]).expect("a block");
    assert_eq!(patch.materials, ["dev"]);
    assert_eq!((patch.weights.len(), patch.weight_bytes()), (64 * 64 * 4, None));
    assert_eq!((g.weights(3, 3), g.hand_paint(3, 3)), ([255, 0, 0, 0], [0; 4]));
}

#[test]
fn paint_covers_by_size_softness_and_strength() {
    let mut g = level(2);
    painted(&mut g, &["grass", "dirt"], vec![]);
    // A hard edge at full strength: all of it, right up to the edge.
    checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [32.0, 32.0], 6.0, 0.0)));
    assert_eq!((g.weights(64, 64), g.weights(75, 64)), ([0, 255, 0, 0], [0, 255, 0, 0]));
    assert_eq!(g.weights(77, 64), [255, 0, 0, 0]);
    // Half strength covers half of what is there, and half of the rest again.
    checked(&mut g, &Op::Stroke(dab(Some(1), 0.5, [12.0, 12.0], 4.0, 0.0)));
    assert_eq!(g.weights(24, 24), [127, 128, 0, 0]);
    checked(&mut g, &Op::Stroke(dab(Some(1), 0.5, [12.0, 12.0], 4.0, 0.0)));
    assert!((190..=192).contains(&g.weights(24, 24)[1]), "{:?}", g.weights(24, 24));
    // A soft edge falls all the way from the middle.
    checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [50.0, 12.0], 8.0, 1.0)));
    let across: Vec<u8> = (100..118).map(|c| g.weights(c, 24)[1]).collect();
    assert!(across[0] > 250 && across[17] == 0 && across.windows(2).all(|w| w[1] <= w[0]), "{across:?}");
    assert!(across.iter().filter(|&&v| v > 0 && v < 250).count() > 10, "{across:?}");
}

#[test]
fn painting_one_material_over_another_keeps_the_sum() {
    let mut g = level(1);
    painted(&mut g, &["a", "b", "c", "d"], vec![]);
    // `checked` adds up every cell after each.
    for k in 0..24u8 {
        let at = [12.0 + f32::from(k % 5) * 2.0, 12.0 + f32::from(k % 7)];
        checked(&mut g, &Op::Stroke(dab(Some(usize::from(k) % 4), 0.37, at, 6.0, 0.8)));
    }
    let mixed = g.weights(30, 30);
    assert!(mixed.iter().all(|&v| v > 0), "{mixed:?}");
}

#[test]
fn a_six_unit_paint_stroke_touches_only_its_blocks() {
    // 160 x 160 units: 25 blocks, 102,400 cells.
    let mut g = level(5);
    painted(&mut g, &["grass", "rock"], vec![steep_rock()]);
    let change = checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [48.0, 48.0], 6.0, 0.6)));
    assert_eq!(change.blocks, [[1, 1]]);
    // 12 units across at 0.5 apart: 24 cells a side.
    assert!(change.work.visited <= 25 * 25, "{:?}", change.work);
    assert!(change.work.hand > 300 && change.work.painted == change.work.hand, "{:?}", change.work);
    assert_eq!((change.work.samples, change.work.cells), (0, 0));
    // A cell belongs to one block, so an edge between two takes both only
    // when the brush reaches over it.
    let change = checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [64.0, 64.0], 6.0, 0.6)));
    assert_eq!(change.blocks, [[1, 1], [2, 1], [1, 2], [2, 2]]);
    // Painting what is already so changes nothing and sends nothing.
    let hard = Op::Stroke(dab(Some(1), 1.0, [100.0, 100.0], 6.0, 0.0));
    checked(&mut g, &hard);
    let change = checked(&mut g, &hard);
    assert!(change.blocks.is_empty() && change.edit.is_empty(), "{:?}", change.work);
}

#[test]
fn a_paint_drag_is_the_stroke_and_one_undo() {
    let mut g = hills(3);
    painted(&mut g, &["grass", "rock", "track"], vec![steep_rock()]);
    let start = g.clone();
    let [x, y] = middle(&g);
    let (mut drag, _) = Drag::begin(&mut g, dab(Some(2), 0.7, [x - 20.0, y], 5.0, 0.6)).expect("begin");
    let mut most = 0;
    for k in 1..=40 {
        let change = drag.extend(&mut g, [x - 20.0 + k as f32, y + (k % 9) as f32]).expect("extend");
        most = most.max(change.work.painted);
    }
    assert!(most < 1_000, "{most} cells painted in one step");
    let mut whole = start.clone();
    whole.apply(&Op::Stroke(drag.stroke().clone())).expect("whole");
    assert!(g == whole, "however the mouse was read");
    // A wider brush, then a narrower one, leaves only the narrower.
    let narrow = Stroke { radius: 2.0, ..drag.stroke().clone() };
    drag.set(&mut g, Stroke { radius: 9.0, ..narrow.clone() }).expect("wide");
    drag.set(&mut g, narrow.clone()).expect("narrow");
    let mut whole = start.clone();
    whole.apply(&Op::Stroke(narrow)).expect("narrow");
    assert!(g == whole);
    let mut history = History::default();
    history.push("Paint", drag.finish());
    history.undo(&mut g).expect("undo").expect("a step");
    assert!(g == start);
}

#[test]
fn hand_paint_wins_over_rules_and_they_never_wipe_it() {
    let mut g = hills(2);
    let at = middle(&g);
    painted(&mut g, &["grass", "rock", "track"], vec![steep_rock()]);
    checked(&mut g, &Op::Stroke(dab(Some(2), 1.0, at, 5.0, 0.3)));
    let hand: Vec<_> = (0..128 * 128).map(|i| g.hand_paint(i % 128, i / 128)).collect();
    let same = |g: &Ground| (0..128 * 128).all(|i| g.hand_paint(i % 128, i / 128) == hand[i]);
    // A wall under it would be rock by rule.
    checked(&mut g, &Op::Stroke(Stroke { soft: 0.4, ..Stroke::new(Brush::Raise { by: 9.0 }, vec![at], 6.0) }));
    assert!(same(&g));
    assert_eq!(g.weights(64, 64), [0, 0, 255, 0]);
    let steep = g.weights(64 + 10, 64);
    assert!(steep[1] > 0 || g.weights(64 + 11, 64)[1] > 0, "past the paint the wall is rock: {steep:?}");
    // New rules, and every rule at full strength everywhere.
    painted(&mut g, &["grass", "rock", "track"], vec![Rule::new(1, vec![]), steep_rock(), Rule::new(1, vec![])]);
    assert!(same(&g));
    assert_eq!((g.weights(64, 64), g.weights(5, 5)), ([0, 0, 255, 0], [0, 255, 0, 0]));
}

#[test]
fn taking_hand_paint_off_shows_the_rules_again() {
    let mut g = hills(2);
    let at = middle(&g);
    painted(&mut g, &["grass", "rock", "track"], vec![steep_rock()]);
    let ruled = g.clone();
    checked(&mut g, &Op::Stroke(dab(Some(2), 1.0, at, 8.0, 0.6)));
    checked(&mut g, &Op::Stroke(dab(None, 1.0, at, 3.0, 0.0)));
    assert_eq!(g.weights(64, 64), ruled.weights(64, 64));
    assert_ne!(g.weights(64 + 9, 64), ruled.weights(64 + 9, 64));
    checked(&mut g, &Op::Fill(Fill { area: Area::All, soft: 0.0, material: None, strength: 1.0 }));
    assert!(g == ruled);
}

#[test]
fn an_area_fills_with_a_soft_edge() {
    let mut g = level(2);
    painted(&mut g, &["grass", "sand"], vec![]);
    let area = Area::Outline { points: vec![[10.0, 10.0], [40.0, 10.0], [40.0, 30.0], [10.0, 30.0]] };
    checked(&mut g, &Op::Fill(Fill { area, soft: 4.0, material: Some(1), strength: 1.0 }));
    assert_eq!((g.weights(50, 40), g.weights(10, 40)), ([0, 255, 0, 0], [255, 0, 0, 0]));
    let edge = g.weights(23, 40)[1];
    assert!(edge > 60 && edge < 195, "{edge}");
}

#[test]
fn a_locked_area_keeps_its_hand_paint() {
    let mut g = level(2);
    painted(&mut g, &["grass", "sand"], vec![]);
    checked(&mut g, &Op::Lock { area: Area::Circle { at: [32.0, 32.0], radius: 4.0 }, on: true });
    checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [32.0, 32.0], 8.0, 0.0)));
    assert_eq!((g.weights(64, 64), g.weights(76, 64)), ([255, 0, 0, 0], [0, 255, 0, 0]));
}

#[test]
fn a_new_list_keeps_hand_paint_with_its_material() {
    let mut g = level(1);
    painted(&mut g, &["grass", "track", "sand"], vec![]);
    checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [8.0, 8.0], 3.0, 0.0)));
    checked(&mut g, &Op::Stroke(dab(Some(2), 1.0, [24.0, 24.0], 3.0, 0.0)));
    // Moved to another place in the list, and with one of them gone.
    painted(&mut g, &["snow", "rock", "sand", "track"], vec![]);
    assert_eq!((g.weights(16, 16), g.weights(48, 48)), ([0, 0, 0, 255], [0, 0, 255, 0]));
    let change = painted(&mut g, &["snow", "track"], vec![]);
    assert_eq!((g.weights(16, 16), g.weights(48, 48)), ([0, 255, 0, 0], [255, 0, 0, 0]));
    assert_eq!(change.blocks, [[0, 0]]);
    // One material for another, hand paint and all.
    let paint = Paint::new(["snow", "ice"]);
    checked(&mut g, &Op::Paint(Repaint { paint, swap: vec![["track".into(), "ice".into()]] }));
    assert_eq!(g.weights(16, 16), [0, 255, 0, 0]);
}

#[test]
fn a_hidden_material_is_as_if_it_were_never_painted() {
    let mut g = hills(2);
    let at = middle(&g);
    painted(&mut g, &["grass", "rock", "track"], vec![steep_rock()]);
    let without = g.clone();
    checked(&mut g, &Op::Stroke(dab(Some(2), 0.8, at, 8.0, 0.6)));
    let painted_on = g.clone();
    let mut paint = g.paint().clone();
    paint.materials[2].shown = false;
    checked(&mut g, &Op::Paint(Repaint { paint: paint.clone(), swap: vec![] }));
    assert!((0..128 * 128).all(|i| g.weights(i % 128, i / 128) == without.weights(i % 128, i / 128)));
    assert!(matches!(g.apply(&Op::Stroke(dab(Some(2), 1.0, at, 4.0, 0.0))), Err(Error::Bad { .. })));
    paint.materials[2].shown = true;
    checked(&mut g, &Op::Paint(Repaint { paint, swap: vec![] }));
    assert!(g == painted_on);
}

#[test]
fn a_block_goes_to_the_game_with_every_material_and_its_weights() {
    let mut g = level(2);
    painted(&mut g, &["starter/a", "shad:b\\c", "dev"], vec![]);
    checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [40.0, 8.0], 4.0, 0.5)));
    checked(&mut g, &Op::Stroke(dab(Some(2), 0.6, [42.0, 10.0], 4.0, 0.5)));
    let (west, east) = (g.patch([0, 0]).expect("west"), g.patch([1, 0]).expect("east"));
    // The game blends across an edge only between the same materials.
    assert_eq!(west.materials, ["starter/a", "shad:b\\c", "dev"]);
    assert_eq!(west.materials, east.materials);
    assert_eq!(west.weight_bytes(), None);
    let bytes = east.weight_bytes().expect("it is painted");
    assert_eq!(bytes.len(), 16_384);
    for r in 0..64 {
        for c in 0..64 {
            let i = (r * 64 + c) * 4;
            assert_eq!(bytes[i..i + 4], g.weights(64 + c, r), "({c}, {r})");
        }
    }
}

#[test]
fn the_ground_says_what_it_is_made_of() {
    let mut g = level(1);
    painted(&mut g, &["grass", "rock"], vec![]);
    checked(&mut g, &Op::Stroke(dab(Some(1), 0.6, [8.0, 8.0], 2.0, 0.0)));
    checked(&mut g, &Op::Stroke(dab(Some(1), 0.4, [20.0, 8.0], 2.0, 0.0)));
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[8.0, 20.0]], 2.0)));
    let most = [[8.0, 8.0], [20.0, 8.0], [8.0, 20.0], [-1.0, 0.0]].map(|at| g.material_at(at));
    assert_eq!(most, [Some(1), Some(0), Some(0), None]);
}

#[test]
fn copies_and_mirrors_take_hand_paint_along() {
    let mut g = level(3);
    painted(&mut g, &["grass", "track"], vec![]);
    checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [20.0, 20.0], 3.0, 0.0)));
    let mut stamp = Stamp::new(Area::Circle { at: [20.0, 20.0], radius: 6.0 }, [70.0, 50.0], 0.0);
    stamp.level = Level::Same;
    checked(&mut g, &Op::Stamp(stamp));
    assert_eq!((g.weights(140, 100), g.weights(148, 100)), ([0, 255, 0, 0], [255, 0, 0, 0]));
    for symmetry in [Symmetry::Mirror, Symmetry::HalfTurn] {
        let mut g = g.clone();
        // A track over the line, so there is something for the seam to blend.
        checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [46.0, 30.0], 5.0, 0.4)));
        checked(&mut g, &Op::Mirror(Mirror { line: [[48.0, 0.0], [48.0, 96.0]], symmetry, seam: 8.0 }));
        for r in 0..192 {
            for c in 0..192 {
                let other = if symmetry == Symmetry::Mirror { [191 - c, r] } else { [191 - c, 191 - r] };
                assert_eq!(g.weights(c, r), g.weights(other[0], other[1]), "({c}, {r}) {symmetry:?}");
            }
        }
        assert_eq!(g.weights(40, 40), [0, 255, 0, 0]);
    }
}

#[test]
fn paint_that_cannot_be_is_refused() {
    let mut g = level(1);
    let before = g.clone();
    let hidden = |k: usize| {
        let mut p = Paint::new(["a", "b"]);
        p.materials[k].shown = false;
        p
    };
    let long = "x".repeat(129);
    for paint in [
        Paint::new(["a", "b", "c", "d", "e"]),
        Paint::new([""; 0]),
        Paint::new(["a", ""]),
        Paint::new(["a", "a"]),
        Paint::new([long.as_str()]),
        hidden(0),
        Paint { rules: vec![Rule::new(2, vec![])], ..Paint::new(["a", "b"]) },
        Paint { rules: vec![Rule::new(0, vec![]); 17], ..Paint::new(["a", "b"]) },
    ] {
        let op = Op::Paint(Repaint { paint, swap: vec![] });
        assert!(matches!(g.apply(&op), Err(Error::Bad { .. })), "{op:?}");
    }
    let swap = vec![["not there".to_owned(), "a".to_owned()]];
    assert!(g.apply(&Op::Paint(Repaint { paint: Paint::new(["a"]), swap })).is_err());
    assert!(g.apply(&Op::Stroke(dab(Some(1), 1.0, [8.0, 8.0], 2.0, 0.0))).is_err(), "there is one material");
    assert!(g.apply(&Op::Stroke(dab(Some(0), 1.5, [8.0, 8.0], 2.0, 0.0))).is_err());
    assert!(g == before);
    assert!(g.apply(&Op::Paint(Repaint { paint: hidden(1), swap: vec![] })).is_ok());
}

#[test]
fn paint_ops_read_back_from_json() {
    let json = r#"{"op":"paint","paint":{"materials":[{"name":"starter/a"},{"name":"dev"}],
        "rules":[{"material":1,"when":[{"by":"slope","from":42,"soft":6},{"by":{"curve":{"reach":2}},"to":0.5}]}]}}"#;
    let op: Op = serde_json::from_str(json).expect("an op");
    let Op::Paint(p) = &op else { panic!("{op:?}") };
    assert_eq!(p.paint.materials[0], Material::new("starter/a"));
    assert_eq!((p.paint.rules[0].on, p.paint.rules[0].strength, p.paint.rules[0].when.len()), (true, 1.0, 2));
    let stroke: Op =
        serde_json::from_str(r#"{"op":"stroke","brush":{"paint":{"material":1}},"path":[[8,8]],"radius":3}"#).expect("a stroke");
    let fill = Op::Fill(Fill { area: Area::All, soft: 0.0, material: None, strength: 1.0 });
    let mut g = level(1);
    for op in [op, stroke, fill] {
        let text = serde_json::to_string(&op).expect("writes");
        assert_eq!(serde_json::from_str::<Op>(&text).expect("reads"), op, "{text}");
        checked(&mut g, &op);
    }
}

#[test]
fn a_layers_size_and_turn_are_in_the_name_that_draws_it_and_nothing_is_painted_again() {
    let mut g = level(2);
    painted(&mut g, &["grass", "dirt"], vec![]);
    let plain = serde_json::to_string(g.paint()).expect("writes");
    assert!(!["times", "turns", "sounds"].iter().any(|k| plain.contains(k)), "{plain}");
    let mut paint = g.paint().clone();
    (paint.materials[1].times, paint.materials[1].turns) = (Some(4), 1);
    let change = checked(&mut g, &Op::Paint(Repaint { paint: paint.clone(), swap: vec![] }));
    assert_eq!(change.blocks.len(), 4, "every patch is told");
    assert_eq!(g.patch([0, 0]).expect("a patch").materials, ["grass", "dirt?times=4&turns=1"]);
    paint.materials[1].sounds = Some(crate::Kind::Snow);
    let change = checked(&mut g, &Op::Paint(Repaint { paint: paint.clone(), swap: vec![] }));
    assert!(change.blocks.is_empty(), "a sound is not seen");
    for (times, turns) in [(Some(0), 0), (Some(17), 0), (None, 4)] {
        (paint.materials[1].times, paint.materials[1].turns) = (times, turns);
        assert!(g.clone().apply(&Op::Paint(Repaint { paint: paint.clone(), swap: vec![] })).is_err());
    }
}

fn stroke(brush: Brush, path: Vec<[f32; 2]>, radius: f32) -> Op {
    Op::Stroke(Stroke { soft: 0.0, ..Stroke::new(brush, path, radius) })
}

#[test]
fn a_blend_softens_a_hard_edge_and_leaves_what_is_even() {
    let mut g = level(2);
    painted(&mut g, &["grass", "dirt"], vec![]);
    checked(&mut g, &Op::Stroke(dab(Some(1), 1.0, [32.0, 32.0], 6.0, 0.0)));
    assert_eq!((g.weights(75, 64), g.weights(77, 64)), ([0, 255, 0, 0], [255, 0, 0, 0]));
    checked(&mut g, &stroke(Brush::BlendPaint { amount: 1.0 }, vec![[38.0, 32.0]], 3.0));
    let across: Vec<u8> = (72..82).map(|c| g.weights(c, 64)[1]).collect();
    assert!(across.windows(2).all(|w| w[1] <= w[0]), "{across:?}");
    assert!(across.iter().filter(|&&v| v > 0 && v < 255).count() >= 2, "{across:?}");
    // The middle of the patch, and the grass far from it, are as they were.
    assert_eq!((g.weights(64, 64), g.weights(100, 64)), ([0, 255, 0, 0], [255, 0, 0, 0]));
    checked(&mut g, &stroke(Brush::BlendPaint { amount: 1.0 }, vec![[12.0, 12.0]], 3.0));
    assert!((0..128 * 128).all(|i| g.weights(i % 128, i / 128).iter().map(|&w| u32::from(w)).sum::<u32>() == 255));
    assert_eq!(g.weights(24, 24), [255, 0, 0, 0], "one layer blended with itself is that layer");
}

#[test]
fn a_stamp_lays_what_is_seen_elsewhere_and_no_heights() {
    let mut g = hills(3);
    painted(&mut g, &["grass", "rock", "track"], vec![steep_rock()]);
    let [x, y] = middle(&g);
    checked(&mut g, &Op::Stroke(dab(Some(2), 1.0, [x, y], 2.0, 0.0)));
    let before = g.clone();
    // The copy goes along the drag, as far from it as it was picked.
    let change = checked(&mut g, &stroke(Brush::CopyPaint { from: [x, y], strength: 1.0 }, vec![[x + 12.0, y], [x + 16.0, y]], 4.0));
    assert_eq!(change.work.samples, 0);
    let ([cx, cy], shift) = ([(g.columns() - 1) / 2, (g.rows() - 1) / 2], 24);
    for (c, r) in [(cx, cy), (cx + 5, cy + 1), (cx - 4, cy - 3)] {
        assert_eq!(g.weights(c + shift, r), before.weights(c, r), "({c}, {r})");
    }
    // Nothing is copied from off the ground.
    checked(&mut g, &stroke(Brush::CopyPaint { from: [x + 47.0, y], strength: 1.0 }, vec![[x, y + 20.0], [x + 9.0, y + 20.0]], 1.0));
    assert_eq!(g.hand_paint(cx, cy + 40).iter().map(|&w| u32::from(w)).sum::<u32>(), 255);
    assert_eq!(g.hand_paint(cx + 18, cy + 40), [0; 4]);
}
