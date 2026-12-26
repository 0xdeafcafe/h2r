//! How much of the sheet a stroke handles, counted rather than timed: the
//! numbers the running game and the window's frame depend on.

use sim_collision::patches::Grid;

use super::{checked, hills, level, middle};
use crate::swath::Swath;
use crate::{Brush, Drag, Op, Stroke};

fn raise(path: Vec<[f32; 2]>, radius: f32) -> Stroke {
    Stroke::new(Brush::Raise { by: 1.0 }, path, radius)
}

#[test]
fn a_six_unit_stroke_touches_only_its_blocks() {
    // The size in the target picture: 160 x 160 units, 25 blocks.
    let mut g = level(5);
    // Inside one block.
    let change = checked(&mut g, &Op::Stroke(raise(vec![[48.0, 48.0]], 6.0)));
    assert_eq!(change.blocks, [[1, 1]]);
    // 12 units across at 0.5 apart is 25 samples a side, of 103,041.
    assert!(change.work.visited <= 25 * 25, "{:?}", change.work);
    assert!(change.work.samples > 300 && change.work.samples <= change.work.visited);
    // On the edge between two, and on the corner of four.
    let change = checked(&mut g, &Op::Stroke(raise(vec![[64.0, 48.0]], 6.0)));
    assert_eq!(change.blocks, [[1, 1], [2, 1]]);
    let change = checked(&mut g, &Op::Stroke(raise(vec![[64.0, 64.0]], 6.0)));
    assert_eq!(change.blocks, [[1, 1], [2, 1], [1, 2], [2, 2]]);
    assert!(change.work.visited <= 25 * 25);
}

#[test]
fn a_long_stroke_looks_at_its_own_strip_only() {
    let mut g = level(5);
    let change = checked(&mut g, &Op::Stroke(raise(vec![[10.0, 10.0], [150.0, 150.0]], 6.0)));
    let sheet = g.columns() * g.rows();
    assert!(change.work.visited * 5 < sheet, "{} of {sheet}", change.work.visited);
    assert!(!change.blocks.contains(&[4, 0]) && !change.blocks.contains(&[0, 4]));
}

#[test]
fn a_drag_step_costs_the_same_however_long_the_stroke_is() {
    let mut g = level(5);
    let (mut drag, _) = Drag::begin(&mut g, raise(vec![[20.0, 80.0]], 6.0)).expect("begin");
    let mut most = 0;
    for k in 1..=100 {
        let change = drag.extend(&mut g, [20.0 + k as f32, 80.0]).expect("extend");
        most = most.max(change.work.visited);
        assert!(change.blocks.len() <= 4, "{:?}", change.blocks);
    }
    // One unit further along: 13 units by 12.
    assert!(most <= 27 * 25, "{most}");
}

#[test]
fn a_scan_visits_every_sample_in_reach_once() {
    let path = vec![[3.0, 4.0], [20.0, 9.5], [20.0, 25.0], [6.0, 12.0], [6.0, 12.0]];
    let swath = Swath::new(path, 3.25);
    let mut seen = vec![0; 64 * 64];
    swath.scan(0, [0.0, 0.0], 0.5, [64, 64], |c, r, _| seen[r * 64 + c] += 1);
    for r in 0..64 {
        for c in 0..64 {
            let reached = swath.near([c as f64 * 0.5, r as f64 * 0.5]).distance <= 3.25;
            let n = seen[r * 64 + c];
            assert!(n <= 1 && (n == 1 || !reached), "({c}, {r}) seen {n}, reached {reached}");
        }
    }
}

#[test]
fn a_patch_is_what_the_running_game_holds() {
    let mut g = hills(3);
    let at = middle(&g);
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![at], 5.0)));
    for id in g.block_ids() {
        let patch = g.patch(id).expect("a block");
        let grid = Grid::new(patch.at, patch.base, patch.heights.clone(), patch.holes).expect("the game takes it");
        assert_eq!(patch.height_bytes().len(), 65 * 65 * 2);
        for r in 0..65 {
            for c in 0..65 {
                let (gc, gr) = (id[0] * 64 + c, id[1] * 64 + r);
                let place = g.place(gc, gr);
                assert_eq!(grid.corner(c, r), [place[0] as f32, place[1] as f32, g.z(gc, gr)]);
                if c < 64 && r < 64 {
                    assert_eq!(grid.hole(c, r), g.hole(gc, gr));
                }
            }
        }
    }
    let middle = g.patch([1, 1]).expect("the middle block");
    assert_eq!(middle.id(), "ground/0/3");
    // Bit `r * 64 + c`, bit 0 of byte 0 first.
    let bytes = middle.hole_bytes().expect("it has a hole");
    assert_eq!((bytes.len(), bytes[32 * 8 + 4] & 1), (512, 1));
    assert_eq!(g.patch([0, 0]).expect("a corner block").hole_bytes(), None);
    assert_eq!(g.patch([3, 0]), None);
}
