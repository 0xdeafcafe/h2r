use ground_edit::Op as GroundOp;

use super::{body, bowls, laid, lake, shaped};
use crate::lake::brims;
use crate::{Level, Look, Note, Shape, Sheet, Waters};

#[test]
fn the_level_is_over_everything_low() {
    // From -4 in the west to 4 in the east.
    let mut ground = shaped(2, |x, _| x / 8.0 - 4.0);
    assert!(Waters::default().lay(&ground).expect("laid").all.is_empty(), "no level, no water");
    ground.apply(&GroundOp::Water { level: Some(0.0) }).expect("a level");
    let pools =
        Waters { level: Level { past: 50.0, ..Level::default() }, ..Waters::default() }.lay(&ground).expect("laid");
    let level = pools.get("level").expect("the level");
    assert_eq!(level.z, Some(0.0));
    let wet = pools.at(&ground, [16.0, 30.0]).expect("wet");
    assert!((wet.depth - 2.0).abs() < 1e-3 && wet.z == 0.0, "{wet:?}");
    assert_eq!(pools.at(&ground, [40.0, 30.0]), None);
    for (x, far) in [(8.0, 24.0), (30.0, 2.0), (31.8, 0.2), (40.0, -8.0)] {
        let shore = level.shore(&ground, [x, 30.0]);
        assert!((shore - far).abs() < 0.05, "{shore} from the shore at {x}");
    }
    // It goes on past the map, as deep as told, and ends there too.
    assert_eq!(pools.at(&ground, [-20.0, 30.0]).map(|w| w.depth), Some(8.0));
    assert_eq!(pools.at(&ground, [90.0, 30.0]).map(|w| w.depth), Some(8.0));
    assert_eq!(pools.at(&ground, [-51.0, 30.0]), None);
}

#[test]
fn a_lake_fills_its_own_hollow_and_no_other() {
    let ground = bowls();
    let pools = laid(&ground, vec![lake([20.0, 32.0], 1.0)]);
    let pool = &pools.all[0];
    assert!(pool.notes.is_empty(), "{:?}", pool.notes);
    let wet = pools.at(&ground, [20.0, 32.0]).expect("wet");
    assert!((wet.depth - 3.0).abs() < 1e-3, "{wet:?}");
    // As low, and not joined to it.
    assert_eq!(pools.at(&ground, [46.0, 32.0]), None);
    // Water at 1 is round: the root of a half of the bowl's 10 across.
    let shore = pool.shore(&ground, [20.0, 32.0]);
    assert!((shore - 7.07).abs() < 0.6, "{shore}");
    assert!(pool.shore(&ground, [46.0, 32.0]) < -5.0, "the other hollow is not near its shore");
    // Over the gap, both.
    let both = laid(&ground, vec![lake([20.0, 32.0], 2.25)]);
    assert!(both.at(&ground, [46.0, 32.0]).is_some());
}

#[test]
fn brims_are_where_a_lake_runs_over() {
    let ground = bowls();
    assert_eq!(brims(&ground, [20.0, 32.0], 0.5), [2.0, 4.0]);
    // From the deeper one it fills the other on the way up.
    assert_eq!(brims(&ground, [46.0, 32.0], 0.5), [4.0]);
    // A lake at a brim is held by it.
    let held = laid(&ground, vec![lake([20.0, 32.0], 2.0)]);
    assert_eq!(held.at(&ground, [46.0, 32.0]), None);
    let full = laid(&ground, vec![lake([20.0, 32.0], 4.0)]);
    assert!(full.all[0].notes.is_empty(), "{:?}", full.all[0].notes);
    // Past the last it runs off the map, and says where.
    let over = laid(&ground, vec![lake([20.0, 32.0], 4.5)]);
    assert!(matches!(over.all[0].notes[..], [Note::RunsOff { .. }]), "{:?}", over.all[0].notes);
}

#[test]
fn water_under_the_ground_is_laid_dry_and_says_so() {
    let ground = shaped(1, |_, _| 5.0);
    let rectangle = Shape::Rectangle { at: [16.0, 16.0], size: [8.0, 8.0], turn: 0.0, z: 1.0 };
    let pools = laid(&ground, vec![lake([16.0, 16.0], 1.0), body("pool", rectangle)]);
    for pool in &pools.all {
        assert_eq!(pool.notes, [Note::Dry], "{}", pool.id);
        assert_eq!(pool.mesh(&ground, &Look::presets()[0], 1_000).expect("a mesh"), Sheet::default());
        assert!(pool.rects(&ground, 64).expect("none").len() <= 1);
    }
    assert_eq!(pools.at(&ground, [16.0, 16.0]), None);
}

#[test]
fn shapes_lie_where_they_are_drawn_on_ground_and_off_it() {
    let ground = shaped(1, |_, _| 0.0);
    let turned = |at: [f32; 2]| body("pool", Shape::Rectangle { at, size: [8.0, 2.0], turn: 90.0, z: 1.5 });
    let pools = laid(&ground, vec![turned([16.0, 16.0])]);
    assert_eq!(pools.at(&ground, [16.0, 19.0]).map(|w| w.depth), Some(1.5));
    assert_eq!(pools.at(&ground, [19.0, 16.0]), None);
    // Its edge in the open is no shore.
    assert!(pools.all[0].shore(&ground, [16.0, 19.9]) > 100.0);
    // Off the map there is no ground to say how deep it is.
    let off = laid(&ground, vec![turned([-40.0, 16.0])]);
    assert!(off.all[0].notes.is_empty());
    assert_eq!(off.at(&ground, [-40.0, 19.0]).map(|w| w.depth), Some(4.0));
}
