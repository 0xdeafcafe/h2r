//! A `vr-tuning` value set with `frame_types::vr_tuning::set` reaches the
//! hand-aim, soft-snap and haptics readers at their next call
//! (docs/extensions/game/vr-head-look.md, "Tuning is content"). One test, so
//! nothing else in this binary reads the global while it is changed.

use frame_types::vr_tuning::{self, VrTuning};
use input::hand_aim::{Frame, HandAim, zoom_gain};
use input::hand_snap::pull;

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

    vr_tuning::reset();
    assert_eq!(zoom_gain(1.5), 0.5);
}
