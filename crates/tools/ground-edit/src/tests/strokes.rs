use super::{checked, hills, level, middle};
use crate::{Brush, Error, Falloff, Ground, Op, Ramp, Side, Stroke};

fn dab(brush: Brush, at: [f32; 2], radius: f32) -> Op {
    Op::Stroke(Stroke::new(brush, vec![at], radius))
}

/// Sample `(c, r)`'s neighbours' greatest height difference, summed over a
/// box: how rough the ground is.
fn roughness(g: &Ground, lo: usize, hi: usize) -> i64 {
    let mut sum = 0;
    for r in lo..hi {
        for c in lo..hi {
            sum += i64::from((g.height(c, r) - g.height(c + 1, r)).abs());
            sum += i64::from((g.height(c, r) - g.height(c, r + 1)).abs());
        }
    }
    sum
}

#[test]
fn a_new_ground_is_level_and_sized_in_blocks() {
    let g = Ground::flat([-2, 1], [5, 3], 1.5).expect("ground");
    assert_eq!((g.columns(), g.rows()), (321, 193));
    assert_eq!(g.size(), [160.0, 96.0]);
    assert_eq!(g.place(0, 0), [-64.0, 32.0]);
    assert_eq!(g.z(320, 192), 1.5);
    assert!(Ground::flat([0, 0], [0, 3], 0.0).is_err());
    assert!(Ground::flat([0, 0], [17, 16], 0.0).is_err());
    assert!(Ground::flat([3_120, 0], [8, 1], 0.0).is_err());
    assert!(Ground::from_samples([0, 0], [1, 1], &[0.0; 12]).is_err());
    assert!(Ground::from_samples([0, 0], [1, 1], &[f32::NAN; 65 * 65]).is_err());
}

#[test]
fn raise_lifts_the_middle_by_the_amount_and_fades_to_nothing() {
    let mut g = level(2);
    checked(&mut g, &dab(Brush::Raise { by: 3.5 }, [32.0, 32.0], 6.0));
    assert_eq!(g.z(64, 64), 3.5);
    // The soft edge starts 40% out, so the top is flat to there.
    assert_eq!(g.z(64 + 4, 64), 3.5);
    assert_eq!(g.z(64 + 12, 64), 0.0);
    let run: Vec<f32> = (64..=76).map(|c| g.z(c, 64)).collect();
    assert!(run.windows(2).all(|w| w[0] >= w[1]), "it only falls away from the middle: {run:?}");
    // It is round.
    assert_eq!(g.z(64 + 8, 64), g.z(64, 64 - 8));
    checked(&mut g, &dab(Brush::Raise { by: -5.0 }, [32.0, 32.0], 6.0));
    assert_eq!(g.z(64, 64), -1.5);
}

#[test]
fn smooth_makes_hills_smoother_and_leaves_level_ground_alone() {
    let mut g = hills(2);
    let rough = roughness(&g, 58, 70);
    let at = middle(&g);
    checked(&mut g, &dab(Brush::Smooth { amount: 1.0 }, at, 8.0));
    assert!(roughness(&g, 58, 70) < rough);
    let mut flat = level(2);
    let change = checked(&mut flat, &dab(Brush::Smooth { amount: 1.0 }, [32.0, 32.0], 8.0));
    assert!(change.edit.is_empty() && change.blocks.is_empty());
}

#[test]
fn flatten_brings_ground_to_one_height_from_the_side_asked() {
    let mut g = hills(2);
    let at = middle(&g);
    let mut hard = Stroke::new(Brush::Flatten { to: Some(0.25), amount: 1.0, side: Side::Both, lean: [0.0; 2] }, vec![at], 5.0);
    hard.soft = 0.0;
    let start = g.clone();
    checked(&mut g, &Op::Stroke(hard.clone()));
    for (c, r) in [(64, 64), (70, 64), (58, 60)] {
        assert_eq!(g.z(c, r), 0.25);
    }
    let mut cut = start.clone();
    hard.brush = Brush::Flatten { to: Some(0.25), amount: 1.0, side: Side::Cut, lean: [0.0; 2] };
    checked(&mut cut, &Op::Stroke(hard.clone()));
    let mut fill = start.clone();
    hard.brush = Brush::Flatten { to: Some(0.25), amount: 1.0, side: Side::Fill, lean: [0.0; 2] };
    checked(&mut fill, &Op::Stroke(hard));
    for r in 56..72 {
        for c in 56..72 {
            assert!(cut.height(c, r) <= start.height(c, r));
            assert!(fill.height(c, r) >= start.height(c, r));
        }
    }
}

#[test]
fn flatten_leans_about_where_it_began() {
    let mut g = hills(2);
    let at = middle(&g);
    let lean = Brush::Flatten { to: Some(1.0), amount: 1.0, side: Side::Both, lean: [0.5, -0.25] };
    let path = vec![at, [at[0] + 6.0, at[1]]];
    checked(&mut g, &Op::Stroke(Stroke { soft: 0.0, ..Stroke::new(lean, path, 4.0) }));
    for (east, north) in [(0.0, 0.0), (8.0, 0.0), (6.0, 3.0), (-3.0, 1.0)] {
        let z = g.at_place([at[0] + east, at[1] + north]).expect("on it").z;
        assert_eq!(z, 1.0 + 0.5 * east - 0.25 * north, "{east} {north}");
    }
    let steep = Brush::Flatten { to: None, amount: 1.0, side: Side::Both, lean: [9.0, 0.0] };
    assert!(g.apply(&Op::Stroke(Stroke::new(steep, vec![at], 4.0))).is_err());
}

#[test]
fn flatten_without_a_height_keeps_the_one_it_began_on() {
    let mut g = hills(2);
    let at = middle(&g);
    let z = g.height(64, 64);
    let path = vec![at, [at[0] + 8.0, at[1]]];
    checked(&mut g, &Op::Stroke(Stroke::new(Brush::Flatten { to: None, amount: 1.0, side: Side::Both, lean: [0.0; 2] }, path, 4.0)));
    assert_eq!(g.height(64, 64), z);
    assert_eq!(g.height(80, 64), z);
}

#[test]
fn cut_out_leaves_a_level_floor_at_its_depth() {
    let mut g = level(2);
    let mut pit = Stroke::new(Brush::CutOut { depth: 4.0 }, vec![[32.0, 32.0]], 6.0);
    pit.soft = 0.25;
    checked(&mut g, &Op::Stroke(pit.clone()));
    assert_eq!((g.z(64, 64), g.z(72, 64), g.z(76, 64)), (-4.0, -4.0, 0.0));
    // Again from the floor of the pit goes deeper; ground already lower stays.
    checked(&mut g, &dab(Brush::Raise { by: -10.0 }, [32.0, 32.0], 1.0));
    let deep = g.z(64, 64);
    pit.path = vec![[37.9, 32.0], [32.0, 32.0]];
    checked(&mut g, &Op::Stroke(pit));
    assert_eq!(g.z(64, 64), deep);
}

#[test]
fn noise_follows_its_seed_and_keeps_to_its_amount() {
    let noise = |seed, ridged| Brush::Noise { by: 1.5, scale: 6.0, octaves: 4, seed, ridged };
    let made = |seed, ridged| {
        let mut g = level(2);
        checked(&mut g, &dab(noise(seed, ridged), [32.0, 32.0], 12.0));
        g
    };
    let g = made(1, false);
    assert_eq!(g, made(1, false));
    assert_ne!(g, made(2, false));
    assert_ne!(g, made(1, true));
    for r in 0..g.rows() {
        for c in 0..g.columns() {
            assert!(g.z(c, r).abs() <= 1.5);
        }
    }
}

#[test]
fn cliff_lifts_the_left_of_the_stroke_and_leaves_the_right() {
    let mut g = level(2);
    // Drawn east, so left is north.
    let stroke = Stroke::new(
        Brush::Cliff { by: 5.0, wall: 1.0, rough: 0.0, seed: 0, facing: None },
        vec![[16.0, 32.0], [48.0, 32.0]],
        10.0,
    );
    checked(&mut g, &Op::Stroke(stroke));
    assert_eq!(g.z(64, 64), 0.0, "the foot is on the line");
    assert_eq!(g.z(64, 66), 5.0, "the top is a wall's width north");
    assert!(g.z(64, 80) > 0.0 && g.z(64, 80) < 5.0, "the top eases back down");
    assert_eq!(g.z(64, 84), 0.0);
    assert!((44..64).all(|r| g.height(64, r) == 0), "south is as it was");
}

#[test]
fn one_dab_of_cliff_faces_the_way_it_is_told() {
    let mut g = level(2);
    let brush = Brush::Cliff { by: 5.0, wall: 1.0, rough: 0.0, seed: 0, facing: Some([0.0, 1.0]) };
    checked(&mut g, &dab(brush, [32.0, 32.0], 10.0));
    // Drawn north, so left is west.
    assert_eq!(g.z(60, 64), 5.0);
    assert_eq!(g.z(68, 64), 0.0);
}

#[test]
fn hole_takes_cells_away_and_fill_puts_them_back() {
    let mut g = level(2);
    let before = g.clone();
    let change = checked(&mut g, &dab(Brush::Hole { fill: false }, [32.0, 32.0], 3.0));
    assert_eq!(change.blocks.len(), 4);
    assert!(g.hole(63, 63) && g.hole(64, 64) && !g.hole(72, 64));
    assert_eq!(change.work.samples, 0);
    checked(&mut g, &dab(Brush::Hole { fill: true }, [32.0, 32.0], 3.0));
    assert_eq!(g, before);
}

#[test]
fn ramp_is_level_across_and_even_along() {
    let mut g = level(3);
    let ramp = Ramp { path: vec![[20.0, 48.0, 0.0], [70.0, 48.0, 10.0]], width: 6.0, soft: 4.0, side: Side::Both };
    checked(&mut g, &Op::Ramp(ramp));
    assert_eq!((g.z(40, 96), g.z(90, 96), g.z(140, 96)), (0.0, 5.0, 10.0));
    for r in 90..=102 {
        assert_eq!(g.z(90, r), 5.0, "level across its width");
    }
    assert!(g.z(90, 106) > 0.0 && g.z(90, 106) < 5.0);
    assert_eq!(g.z(90, 110), 0.0, "the bank ends where the soft edge does");
}

#[test]
fn a_ramp_that_only_fills_leaves_higher_ground() {
    let mut g = hills(2);
    let start = g.clone();
    let [x, y] = middle(&g);
    let ramp = Ramp { path: vec![[x - 20.0, y, 0.0], [x + 20.0, y, 1.0]], width: 4.0, soft: 2.0, side: Side::Fill };
    checked(&mut g, &Op::Ramp(ramp));
    for r in 0..g.rows() {
        for c in 0..g.columns() {
            assert!(g.height(c, r) >= start.height(c, r));
        }
    }
}

#[test]
fn a_bend_in_a_cliff_has_no_spike() {
    let mut g = level(3);
    let brush = Brush::Cliff { by: 4.0, wall: 2.0, rough: 0.0, seed: 0, facing: None };
    let mut stroke = Stroke::new(brush, vec![[24.0, 48.0], [48.0, 48.0], [48.0, 24.0]], 8.0);
    stroke.falloff = Falloff::Linear;
    checked(&mut g, &Op::Stroke(stroke));
    // Left of the way east then south is north then east: the outside of the
    // bend rises all the way round, the inside stays level.
    assert_eq!(g.z(92, 92), 0.0);
    assert!(g.z(101, 101) > 3.0);
}

#[test]
fn what_cannot_be_drawn_is_refused_and_changes_nothing() {
    let mut g = hills(2);
    let before = g.clone();
    let at = middle(&g);
    for op in [
        dab(Brush::Raise { by: f32::NAN }, at, 6.0),
        dab(Brush::Raise { by: 1.0 }, at, 0.0),
        dab(Brush::Raise { by: 1.0 }, [f32::INFINITY, 0.0], 6.0),
        dab(Brush::Smooth { amount: 1.5 }, at, 6.0),
        dab(Brush::Noise { by: 1.0, scale: 0.0, octaves: 4, seed: 0, ridged: false }, at, 6.0),
        Op::Stroke(Stroke::new(Brush::Raise { by: 1.0 }, vec![], 6.0)),
        Op::Ramp(Ramp { path: vec![[0.0; 3]], width: 4.0, soft: 2.0, side: Side::Both }),
    ] {
        assert!(matches!(g.apply(&op), Err(Error::Bad { .. })), "{op:?}");
        assert_eq!(g, before);
    }
}

#[test]
fn a_block_taller_than_the_game_holds_is_refused_whole() {
    let mut g = level(2);
    checked(&mut g, &dab(Brush::Raise { by: 120.0 }, [16.0, 16.0], 6.0));
    let before = g.clone();
    let refused = g.apply(&dab(Brush::Raise { by: 20.0 }, [16.0, 16.0], 6.0));
    assert!(matches!(refused, Err(Error::TooTall { block: [0, 0], .. })), "{refused:?}");
    assert_eq!(g, before);
}

#[test]
fn an_op_reads_back_from_its_own_json() {
    let ops = [
        dab(Brush::Raise { by: 3.4 }, [1.0, 2.0], 6.0),
        dab(Brush::Cliff { by: 5.0, wall: 1.0, rough: 0.5, seed: 3, facing: None }, [1.0, 2.0], 6.0),
        Op::Ramp(Ramp { path: vec![[0.0; 3], [4.0, 0.0, 1.0]], width: 4.0, soft: 2.0, side: Side::Cut }),
    ];
    for op in ops {
        let text = serde_json::to_string(&op).expect("write");
        assert_eq!(serde_json::from_str::<Op>(&text).expect("read"), op, "{text}");
    }
    let short = r#"{"op":"stroke","brush":{"raise":{"by":2}},"path":[[4,4]],"radius":6}"#;
    let Op::Stroke(s) = serde_json::from_str(short).expect("defaults") else { panic!("a stroke") };
    assert_eq!((s.soft, s.falloff), (0.6, Falloff::Smooth));
}
