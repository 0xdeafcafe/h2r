//! A `vr-tuning` value set with `vr_tuning::set` reaches the
//! hand-aim, soft-snap and haptics readers at their next call
//! (docs/extensions/game/vr-head-look.md, "Tuning is content"). One test, so
//! nothing else in this binary reads the global while it is changed.

use vr_tuning::{self, VrTuning};
use input_hands::hand_aim::{Frame, HandAim, zoom_gain};
use input_hands::hand_snap::pull;

fn frame(rx: f32) -> Frame {
    Frame {
        dt: 1.0 / 30.0,
        game_yaw: 0.3,
        aim_q: [0.0, 0.0, 0.0, 1.0],
        aim_p: [0.2, -0.3, -0.4],
        head_q: [0.0, 0.0, 0.0, 1.0],
        camera: [10.0, 4.0, 1.0],
        eye: [10.0, 4.0, 1.6],
        reach: 50.0,
        rx,
        zoom: 1.0,
    }
}

/// How far the rig turns in the tick after a seeding tick, stick full right.
fn turn() -> f32 {
    let mut aim = HandAim::new();
    let first = aim.step(&frame(0.0), |_, _| None).rig;
    aim.step(&frame(1.0), |_, _| None).rig - first
}

#[test]
fn a_changed_tag_value_reaches_each_reader() {
    vr_tuning::reset();
    let stock_turn = turn();
    assert!((stock_turn + 2.1 / 30.0).abs() < 1e-5, "the default is the old 2.1 rad/s: {stock_turn}");
    assert_eq!(zoom_gain(1.5), 0.5);
    assert_eq!(pull(0.0), 1.0);
    assert!(pull(7.0f32.to_radians()) == 0.0, "outside the old 6 degree cone");

    let mut t = VrTuning::default();
    t.hand_aim.turn_rate = 4.2;
    t.hand_aim.zoom_gain_max = 0.25;
    t.snap.cone_deg = 8.0;
    vr_tuning::set(t);
    assert!((turn() / stock_turn - 2.0).abs() < 1e-4, "twice the rate turns twice as far");
    assert_eq!(zoom_gain(1.5), 0.25);
    assert!(pull(7.0f32.to_radians()) > 0.0, "inside the new 8 degree cone");

    // By steps: one for a push, however long it is held, and one more after
    // the stick has come back.
    let mut t = VrTuning::default();
    t.hand_aim.turn_step_deg = 30.0;
    vr_tuning::set(t);
    let mut aim = HandAim::new();
    // The game takes each yaw that is written.
    let first = aim.step(&frame(0.0), |_, _| None);
    let (mut last, mut yaw) = (first.rig, first.yaw);
    let turned: Vec<f32> = [1.0, 1.0, 0.4, 1.0, 0.0, 1.0, -1.0, 0.1, -0.6]
        .map(|rx| {
            let out = aim.step(&Frame { game_yaw: yaw, ..frame(rx) }, |_, _| None);
            let rig = out.rig;
            yaw = out.yaw;
            let by = (rig - std::mem::replace(&mut last, rig)).to_degrees();
            (by + 180.0).rem_euclid(360.0) - 180.0
        })
        .into();
    let want = [-30.0, 0.0, 0.0, 0.0, 0.0, -30.0, 0.0, 0.0, 30.0];
    assert!(turned.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-2), "{turned:?}");

    // Walking by the hand leaves the stick as the hand's yaw has it.
    let looks_left = Frame { head_q: [0.0, 0.5f32.sin(), 0.0, 0.5f32.cos()], ..frame(0.0) };
    let walks = |by| {
        let mut t = VrTuning::default();
        t.hand_aim.walk_by = by;
        vr_tuning::set(t);
        HandAim::new().step(&looks_left, |_, _| None).rotate
    };
    assert!(walks(vr_tuning::WalkBy::Head).abs() > 0.5);
    assert_eq!(walks(vr_tuning::WalkBy::Hand), 0.0);

    vr_tuning::reset();
    assert_eq!(zoom_gain(1.5), 0.5);
}
