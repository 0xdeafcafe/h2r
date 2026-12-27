use std::collections::HashMap;

use super::{checked, level};
use crate::cave::{Plan, is_mouth};
use crate::{Brush, Budget, Cave, Climber, Error, Ground, Join, Mirror, Op, Recipe, Step, Stroke, Symmetry};

/// Three blocks by three, level at 0 but for a ridge 8 high across the middle
/// of it, along x: its sides go up 8 over 8 units, its top is 24 wide.
pub(super) fn ridge() -> Ground {
    let side = 3 * 64 + 1;
    let z = |i: usize| {
        let y = (i / side) as f32 * 0.5;
        (y - 28.0).min(68.0 - y).clamp(0.0, 8.0)
    };
    Ground::from_samples([0, 0], [3, 3], &(0..side * side).map(z).collect::<Vec<_>>()).expect("a ridge")
}

pub(super) const PLAN: Plan = Plan { width: 3.0, height: 2.2, room: 0.0, rough: 0.25, seed: 3, depth: 0.0, out: false };

pub(super) fn planned(g: &Ground, plan: Plan, points: &[[f32; 2]]) -> Cave {
    plan.cave("den", g, points).unwrap_or_else(|e| panic!("{points:?}: {e}"))
}

type Key = [u32; 3];

/// Checks that ground, strips and rock close: every edge has another face on
/// its other side, facing the same way, but for the sheet's own edge.
fn assert_closed(g: &Ground) {
    let b = g.triangles(&Budget::default()).expect("triangles");
    assert!(b.count() <= Budget::default().triangles);
    assert_eq!(b.faces().count(), b.count());
    let key = |p: [f32; 3]| -> Key { p.map(|v| (v + 0.0).to_bits()) };
    let mut edges: HashMap<(Key, Key), i32> = HashMap::new();
    for f in b.faces() {
        for k in 0..3 {
            *edges.entry((key(f[k]), key(f[(k + 1) % 3]))).or_default() += 1;
        }
    }
    let (lo, size) = (g.place(0, 0), g.size());
    let bounds = [0, 1].map(|a| [lo[a] as f32, lo[a] as f32 + size[a]]);
    for (&(p, q), &n) in &edges {
        let border = (0..2).any(|a| p[a] == q[a] && bounds[a].contains(&f32::from_bits(p[a])));
        let back = edges.get(&(q, p)).copied().unwrap_or(0);
        assert!(border || n == back, "a crack from {:?} to {:?}", p.map(f32::from_bits), q.map(f32::from_bits));
    }
}

/// Checks that every face of a cave looks at the middle of the ring nearest
/// to it, not into the rock.
fn assert_faces_in(g: &Ground) {
    for dug in g.caves() {
        let mut out = 0;
        for f in &dug.lining.faces {
            let p = f.map(|c| c.0.map(f64::from));
            let (u, v) = ([0, 1, 2].map(|k| p[1][k] - p[0][k]), [0, 1, 2].map(|k| p[2][k] - p[0][k]));
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            assert!(n.iter().map(|v| v * v).sum::<f64>().sqrt() > 1e-6, "a face with no size: {p:?}");
            let middle = [0, 1, 2].map(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0);
            let far = |r: &&crate::cave::Ring| (0..2).map(|k| (f64::from(r.at[k]) - middle[k]).powi(2)).sum::<f64>();
            let ring = dug.lining.rings().iter().min_by(|a, b| far(a).total_cmp(&far(b))).expect("rings");
            let eye = [f64::from(ring.at[0]), f64::from(ring.at[1]), f64::from(ring.at[2]) + f64::from(ring.high) * 0.45];
            let to = [0, 1, 2].map(|k| eye[k] - middle[k]);
            out += usize::from((0..3).map(|k| n[k] * to[k]).sum::<f64>() < 0.0);
        }
        // The rock over a mouth looks out, past the ring it stands on.
        let over = dug.lining.mouths().len() * 10;
        assert!(out <= over, "{out} faces look into the rock");
    }
}

#[test]
fn a_drag_into_a_hillside_is_a_level_tunnel_with_one_mouth() {
    let mut g = ridge();
    // It starts well before the foot of the hill.
    let cave = planned(&g, PLAN, &[[48.0, 10.0], [48.0, 46.0]]);
    assert!(cave.path[0][1] > 24.0 && cave.path[0][1] <= 28.5, "it opens at the foot of the hill: {:?}", cave.path);
    assert!(cave.path.iter().all(|p| p[2].abs() < 0.31), "{:?}", cave.path);
    let change = checked(&mut g, &Op::Cave(cave));
    assert!(change.blocks.contains(&[1, 0]) || change.blocks.contains(&[1, 1]));
    let dug = &g.caves()[0];
    assert_eq!(dug.lining.mouths().len(), 1);
    assert_eq!(dug.lining.mouths()[0][0], 0, "at its first ring");
    assert_eq!(g.joins().len(), 1);
    assert!(is_mouth(&g.joins()[0].id));
    // The ground is open at the mouth and whole over the tunnel.
    assert!(g.at_place([48.0, 30.0]).is_none() && g.at_place([48.0, 44.0]).is_some());
    assert_closed(&g);
    assert_faces_in(&g);
}

#[test]
fn a_tunnel_that_comes_through_a_hill_ends_there_with_a_second_mouth() {
    let mut g = ridge();
    let cave = planned(&g, Plan { room: 5.0, ..PLAN }, &[[40.0, 20.0], [46.0, 48.0], [40.0, 90.0]]);
    assert_eq!(cave.room, 0.0, "no chamber: it comes out");
    let end = cave.path[cave.path.len() - 1];
    assert!((end[1] - 68.0).abs() < 1.5 && end[2].abs() < 0.35, "{end:?}");
    checked(&mut g, &Op::Cave(cave));
    assert_eq!(g.caves()[0].lining.mouths().len(), 2);
    assert_closed(&g);
    assert_faces_in(&g);
}

#[test]
fn on_a_field_it_goes_down_until_there_is_ground_for_a_roof() {
    let mut g = level(3);
    let short = PLAN.cave("den", &g, &[[48.0, 40.0], [48.0, 44.0]]).unwrap_err().to_string();
    assert!(short.contains("further in"), "{short}");
    let cave = planned(&g, PLAN, &[[48.0, 30.0], [48.0, 60.0]]);
    let end = cave.path[cave.path.len() - 1];
    assert!((-4.0..-2.7).contains(&end[2]), "{end:?}");
    let deep = planned(&g, Plan { depth: 3.0, ..PLAN }, &[[48.0, 30.0], [48.0, 60.0]]);
    assert!((deep.path[deep.path.len() - 1][2] - end[2] + 3.0).abs() < 0.3);
    checked(&mut g, &Op::Cave(cave));
    assert_eq!(g.caves()[0].lining.mouths().len(), 1);
    assert_closed(&g);
    assert_faces_in(&g);

    // The same with a way up again at its end.
    let mut g = level(3);
    let through = planned(&g, Plan { out: true, ..PLAN }, &[[48.0, 26.0], [48.0, 70.0]]);
    assert_eq!(through.path[through.path.len() - 1][2], 0.0);
    checked(&mut g, &Op::Cave(through));
    assert_eq!(g.caves()[0].lining.mouths().len(), 2);
    assert_closed(&g);
}

#[test]
fn a_higher_cave_goes_deeper_where_its_roof_would_go() {
    let mut g = level(3);
    let was = planned(&g, PLAN, &[[48.0, 30.0], [48.0, 60.0]]);
    let high = Cave { height: was.height + 1.0, ..was.clone() }.under_roof(&was, &g);
    let floor = |c: &Cave| c.path[c.path.len() - 1][2];
    assert!((0.6..1.0).contains(&(floor(&was) - floor(&high))), "{high:?}");
    assert_eq!(high.path[0], was.path[0], "its opening stays");
    checked(&mut g, &Op::Cave(high));
    assert_eq!(g.caves()[0].lining.mouths().len(), 1);
    assert_closed(&g);
    // Under a hill there is room for it as it is.
    let g = ridge();
    let was = planned(&g, PLAN, &[[48.0, 20.0], [48.0, 48.0]]);
    let high = Cave { height: was.height + 1.0, ..was.clone() };
    assert_eq!(high.under_roof(&was, &g), high);
}

#[test]
fn a_chamber_is_wider_than_the_way_to_it_and_closed() {
    let mut g = ridge();
    let cave = planned(&g, Plan { room: 5.0, ..PLAN }, &[[48.0, 20.0], [48.0, 48.0]]);
    assert_eq!(cave.room, 5.0);
    checked(&mut g, &Op::Cave(cave));
    let lining = &g.caves()[0].lining;
    let widest = lining.rings().iter().map(|r| r.half).fold(0.0, f32::max);
    assert!((4.5..=5.0).contains(&widest), "{widest}");
    assert_eq!(lining.mouths().len(), 1);
    assert!(g.cave_at([52.0, 48.0]).is_some() && g.cave_at([52.0, 38.0]).is_none());
    assert_closed(&g);
    assert_faces_in(&g);
}

#[test]
fn a_bend_and_a_shaking_hand_still_close() {
    let mut g = ridge();
    let shaken: Vec<[f32; 2]> = (0..80)
        .map(|k| {
            let t = k as f32 * 0.5;
            [24.0 + t * 0.9 + 0.2 * (k % 3) as f32, 22.0 + (t * 1.5).min(26.0) + 0.15 * (k % 2) as f32]
        })
        .collect();
    let dig = Op::Cave(planned(&g, PLAN, &shaken));
    checked(&mut g, &dig);
    assert_closed(&g);
    assert_faces_in(&g);
}

#[test]
fn digging_again_moves_it_and_filling_in_gives_the_ground_back() {
    let mut g = ridge();
    let before = g.clone();
    let cave = planned(&g, PLAN, &[[48.0, 20.0], [48.0, 46.0]]);
    checked(&mut g, &Op::Cave(cave.clone()));
    let wider = Cave { width: 5.0, height: 3.0, ..cave.clone() };
    checked(&mut g, &Op::Cave(wider));
    assert_eq!((g.caves().len(), g.joins().len()), (1, 1));
    assert_closed(&g);
    let deeper = g.caves()[0].cave.deeper(&g, 1.0);
    assert_eq!(deeper.path[0], cave.path[0], "its opening stays on the ground");
    assert!(deeper.path[deeper.path.len() - 1][2] < cave.path[cave.path.len() - 1][2] - 0.9);
    checked(&mut g, &Op::Cave(deeper));
    assert_closed(&g);
    checked(&mut g, &Op::Uncave { id: "den".into() });
    assert_eq!(g, before);
    assert!(g.apply(&Op::Uncave { id: "den".into() }).is_err());
}

#[test]
fn a_stretch_taken_out_of_the_middle_leaves_two_caves() {
    let mut g = ridge();
    let dig = Op::Cave(planned(&g, PLAN, &[[48.0, 20.0], [48.0, 80.0]]));
    checked(&mut g, &dig);
    assert!(g.cave_without("den", &[[10.0, 10.0]], 2.0).is_none());
    let ops = g.cave_without("den", &[[49.0, 47.0], [48.0, 49.0]], 2.0).expect("it meets it");
    let names: Vec<&str> = ops.iter().map(|op| if let Op::Cave(c) = op { c.id.as_str() } else { "" }).collect();
    assert_eq!(names, ["den", "den-2"]);
    for op in &ops {
        checked(&mut g, op);
    }
    assert_eq!(g.caves().iter().map(|c| c.lining.mouths().len()).collect::<Vec<_>>(), [1, 1]);
    assert!(g.cave_at([48.0, 48.0]).is_none());
    assert_closed(&g);
    // Its opening gone, there is no way in: all of that part goes.
    let ops = g.cave_without("den", &[[48.0, 24.0], [48.0, 34.0]], 2.0).expect("it meets it");
    assert_eq!(ops, [Op::Uncave { id: "den".into() }]);
}

#[test]
fn a_cave_says_what_it_cannot_be() {
    let mut g = ridge();
    let cave = planned(&g, PLAN, &[[48.0, 20.0], [48.0, 46.0]]);
    let why = |g: &mut Ground, c: Cave| match g.apply(&Op::Cave(c)) {
        Err(Error::Bad { why, .. }) => why,
        other => panic!("{other:?}"),
    };
    let buried = Cave { path: cave.path.iter().map(|p| [p[0], p[1] + 12.0, p[2] - 6.0]).collect(), ..cave.clone() };
    assert!(why(&mut g, buried).contains("no opening"));
    let shallow = Cave { path: vec![[20.0, 10.0, 0.0], [20.0, 20.0, 0.0]], ..cave.clone() };
    assert!(why(&mut g, shallow).contains("no roof"));
    let sharp = Cave { path: vec![[48.0, 28.0, 0.0], [48.0, 48.0, 0.0], [48.8, 34.0, 0.0]], ..cave.clone() };
    let said = why(&mut g, sharp);
    assert!(said.contains("too tightly") || said.contains("into itself"), "{said}");
    let off = Cave { path: vec![[48.0, 28.0, 0.0], [120.0, 48.0, 0.0]], ..cave.clone() };
    assert!(why(&mut g, off).contains("leaves the ground"));
    // Two caves do not cross, and a mouth is no one else's join.
    checked(&mut g, &Op::Cave(cave.clone()));
    let across = planned(&g, PLAN, &[[42.0, 20.0], [44.0, 40.0], [56.0, 48.0]]);
    assert!(why(&mut g, Cave { id: "other".into(), ..across }).contains("den"));
    let id = g.joins()[0].id.clone();
    assert!(g.apply(&Op::Unjoin { id: id.clone() }).is_err());
    let outline = vec![[10.0, 10.0, 0.0], [14.0, 10.0, 0.0], [12.0, 13.0, 0.0]];
    assert!(g.apply(&Op::Join(Join { id, outline, blend: 0.0 })).is_err());
}

#[test]
fn who_fits_goes_by_width_height_and_slope() {
    let mut g = level(3);
    let dig = Op::Cave(planned(&g, PLAN, &[[48.0, 30.0], [48.0, 64.0]]));
    checked(&mut g, &dig);
    let dug = &g.caves()[0];
    let who = |width, tall, slope| Climber { name: "car".into(), width, tall, slope, step: None };
    assert_eq!(dug.lets(&who(1.8, Some(1.2), Some(35.0))).ok, Some(true));
    assert_eq!(dug.lets(&who(2.9, Some(1.2), Some(35.0))).ok, Some(false), "too wide");
    assert_eq!(dug.lets(&who(1.8, Some(2.4), Some(35.0))).ok, Some(false), "too high");
    assert_eq!(dug.lets(&who(1.8, Some(1.2), Some(10.0))).ok, Some(false), "too steep");
    assert_eq!(dug.lets(&who(1.8, None, Some(35.0))).ok, None);
    assert!(dug.cave.clear(0.5) > dug.cave.clear(2.5));
}

#[test]
fn digging_down_to_a_roof_is_told_and_new_ground_leaves_it_alone() {
    let mut g = ridge();
    let dig = Op::Cave(planned(&g, PLAN, &[[48.0, 20.0], [48.0, 46.0]]));
    checked(&mut g, &dig);
    assert!(g.thin_roofs().is_empty());
    let fresh = crate::Regenerate::new(crate::Area::All, crate::Style::Hills, 5);
    checked(&mut g, &Op::Regenerate(fresh));
    assert!(g.thin_roofs().is_empty(), "{:?}", g.thin_roofs());
    assert_closed(&g);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Raise { by: -7.0 }, vec![[48.0, 44.0]], 5.0)));
    let thin = g.thin_roofs();
    assert_eq!(thin.len(), 1);
    assert!((thin[0].1[1] - 44.0).abs() < 4.0, "{thin:?}");
}

#[test]
fn a_game_without_the_rock_has_the_ground_closed_over_it() {
    let mut g = ridge();
    let shut: Vec<_> = g.block_ids().filter_map(|b| g.patch(b)).collect();
    let cave = planned(&g, PLAN, &[[48.0, 20.0], [48.0, 46.0]]);
    g.apply(&Op::Cave(cave.clone())).expect("a cave");
    assert_eq!(g.patches_with(g.block_ids(), &[]), shut);
    let open: Vec<_> = g.block_ids().filter_map(|b| g.patch(b)).collect();
    assert_eq!(g.patches_with(g.block_ids(), std::slice::from_ref(&cave)), open);
    assert_ne!(open, shut);
    let recipe = Recipe { at: [0, 0], blocks: [3, 3], z: 0.0, steps: Vec::new(), pools: Vec::new() };
    let mut steps = vec![Step::new("Cave", vec![Op::Cave(cave.clone())])];
    assert_eq!(Recipe { steps: steps.clone(), ..recipe.clone() }.caves(), [cave]);
    steps.push(Step::new("Fill in", vec![Op::Uncave { id: "den".into() }]));
    let filled = Recipe { steps, ..recipe };
    assert!(filled.caves().is_empty());
    assert_eq!(Recipe::parse(&filled.text().expect("text")).expect("it reads"), filled);
}

/// The ridge with a cave in its near side, west of its middle, and a line
/// from north to south through the middle that keeps the west.
fn half_dug() -> (Ground, Mirror) {
    let mut g = ridge();
    let dig = Op::Cave(planned(&g, PLAN, &[[20.0, 20.0], [20.0, 46.0]]));
    checked(&mut g, &dig);
    (g, Mirror { line: [[48.0, 0.0], [48.0, 96.0]], symmetry: Symmetry::Mirror, seam: 0.0 })
}

#[test]
fn a_mirror_digs_the_cave_on_the_other_half_in_place_of_what_was_there() {
    let (mut g, m) = half_dug();
    let old = Cave { id: "old".into(), ..planned(&g, PLAN, &[[76.0, 20.0], [76.0, 44.0]]) };
    checked(&mut g, &Op::Cave(old));
    let was = g.clone();
    let done = g.apply(&Op::Mirror(m.clone())).expect("a mirror");
    let ids: Vec<&str> = g.caves().iter().map(|c| c.cave.id.as_str()).collect();
    assert_eq!(ids, ["den", "den-b"]);
    let ends = |c: &Cave| (c.path[0], c.path[c.path.len() - 1]);
    let ((from, to), (from_b, to_b)) = (ends(&g.caves()[0].cave), ends(&g.caves()[1].cave));
    for (a, b) in [(from, from_b), (to, to_b)] {
        assert!((a[0] + b[0] - 96.0).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3 && a[2] == b[2], "{a:?} {b:?}");
    }
    assert_eq!(g.joins().len(), 2);
    assert!(m.caves_left(&g).is_empty());
    assert_closed(&g);
    assert_faces_in(&g);
    // One edit, there and back.
    let both = g.clone();
    g.replay(&done.edit.inverse()).expect("undo");
    assert!(g.same(&was));
    g.replay(&done.edit).expect("redo");
    assert!(g.same(&both));
}

#[test]
fn a_cave_over_the_line_stays_and_one_with_no_room_there_is_left_out() {
    let (mut g, m) = half_dug();
    // It ends 2 past the line.
    let over = Cave { id: "over".into(), ..planned(&g, PLAN, &[[34.0, 20.0], [36.0, 40.0], [50.0, 48.0]]) };
    checked(&mut g, &Op::Cave(over));
    g.apply(&Op::Mirror(m.clone())).expect("a mirror");
    let ids: Vec<&str> = g.caves().iter().map(|c| c.cave.id.as_str()).collect();
    assert_eq!(ids, ["den", "over", "den-b"]);

    // With the line nearer, the copy would run into the cave itself.
    let (mut g, _) = half_dug();
    let near = Mirror { line: [[21.6, 0.0], [21.6, 96.0]], symmetry: Symmetry::Mirror, seam: 0.0 };
    g.apply(&Op::Mirror(near.clone())).expect("a mirror");
    assert_eq!(g.caves().len(), 1);
    assert_eq!(near.caves_left(&g), ["den"]);
    assert_closed(&g);
}

#[test]
fn a_recipe_knows_the_caves_a_mirror_dug() {
    let cave = planned(&level(3), PLAN, &[[20.0, 30.0], [20.0, 64.0]]);
    let mirror = Op::Mirror(Mirror { line: [[48.0, 0.0], [48.0, 96.0]], symmetry: Symmetry::HalfTurn, seam: 0.0 });
    let mut steps = vec![Step::new("Mirror", vec![mirror])];
    let recipe = |steps: &[Step]| Recipe { at: [0, 0], blocks: [3, 3], z: 0.0, steps: steps.to_vec(), pools: Vec::new() };
    assert!(recipe(&steps).caves().is_empty());
    steps.insert(0, Step::new("Cave", vec![Op::Cave(cave)]));
    let ids: Vec<String> = recipe(&steps).caves().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["den", "den-b"]);
}
