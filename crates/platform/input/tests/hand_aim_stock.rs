//! Hand aim's stock outputs for one fixed input trace: the facing the
//! tick writes (yaw, pitch, rig, rotate, convergence) at chosen ticks, and
//! the ticks on which the melee and reload gestures fire. The sim boundary
//! work moved where the tick's inputs come from (docs/extensions/game/
//! vr-head-look.md, "Admitted inputs"), not what the step does with them,
//! so these numbers stay put.

use input::gestures::Gestures;
use input::hand_aim::{Frame, HandAim};
use input::hands::{Hand, Pose};

const TICK: f32 = 1.0 / 30.0;

fn frame(i: u32, game_yaw: f32) -> Frame {
    let a = 0.012 * i as f32;
    let b = 0.004 * i as f32;
    let (sy, cy) = (a / 2.0).sin_cos();
    let (sp, cp) = (b / 2.0).sin_cos();
    // Turn about +y by `a`, then pitch about +x by `b`.
    let q = [cy * sp, sy * cp, -sy * sp, cy * cp];
    Frame {
        dt: TICK,
        game_yaw,
        aim_q: q,
        aim_p: [0.2, -0.3, -0.4],
        head_q: [0.0, 0.0, 0.0, 1.0],
        camera: [10.0, 4.0, 1.0],
        eye: [10.0, 4.0, 1.6],
        reach: 50.0,
        rx: if i == 40 { 1.0 } else { 0.0 },
        zoom: if (30..60).contains(&i) { 4.0 } else { 1.0 },
    }
}

/// `(yaw, pitch, rig, rotate, distance)` per tick of the 90-tick trace.
fn run() -> Vec<[f32; 5]> {
    let mut aim = HandAim::new();
    let mut yaw = 0.3;
    (0..90)
        .map(|i| {
            let out = aim.step(&frame(i, yaw), |_, _| {
                (i % 7 != 3).then_some(20.0 + (i % 5) as f32)
            });
            yaw = out.yaw.rem_euclid(std::f32::consts::TAU);
            [out.yaw, out.pitch, out.rig, out.rotate, out.distance]
        })
        .collect()
}

#[test]
fn the_stock_facing_trace_is_pinned() {
    let got = run();
    let rows: Vec<(usize, [f32; 5])> = got
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, _)| i % 10 == 0 || *i == 89)
        .collect();
    assert_eq!(PINNED.len(), rows.len(), "PIN {rows:?}");
    for ((i, want), (_, row)) in PINNED.iter().zip(&rows) {
        for k in 0..5 {
            assert!(
                (row[k] - want[k]).abs() < 1e-5,
                "tick {i} field {k}: {} vs {}; PIN {rows:?}",
                row[k],
                want[k]
            );
        }
    }
}

const PINNED: &[(usize, [f32; 5])] = &[
    (0, [0.29674056, -0.034679525, 0.3, 0.0032594204, 20.0]),
    (10, [0.39404726, 0.006518058, 0.3, -0.09404731, 28.183514]),
    (20, [0.5135835, 0.04082516, 0.3, -0.21358347, 23.027012]),
    (30, [0.62253237, 0.07587959, 0.3, -0.32253242, 22.012125]),
    (
        40,
        [0.12608626, 0.086426035, 6.0595865, -0.34968495, 23.602562],
    ),
    (
        50,
        [0.15567061, 0.0947624, 6.0595865, -0.37926984, 22.348242],
    ),
    (
        60,
        [0.22167444, 0.12015218, 6.0595865, -0.44527364, 24.462248],
    ),
    (
        70,
        [0.48427776, 0.20727383, 6.0595865, -0.70787644, 22.61499],
    ),
    (
        80,
        [0.66303265, 0.2730461, 6.0595865, -0.88663125, 28.254892],
    ),
    (89, [0.7938381, 0.3142345, 6.0595865, -1.0174372, 24.982685]),
];

fn hand(p: [f32; 3], v: [f32; 3]) -> Hand {
    let at = Pose {
        q: [0.0, 0.0, 0.0, 1.0],
        p,
    };
    Hand {
        grip: at,
        aim: at,
        v,
        w: [0.0; 3],
        ok: 3,
    }
}

fn pitched(deg: f32) -> Hand {
    let half = deg.to_radians() / 2.0;
    let mut h = hand([0.3, -0.3, -0.3], [0.0; 3]);
    h.aim.q = [half.sin(), 0.0, 0.0, half.cos()];
    h
}

/// Ticks (0-based) on which `(melee, reload)` fire for one fixed trace:
/// a thrust, a flick down and up, then a left grip press at the gun.
fn gesture_ticks() -> Vec<(u32, bool, bool)> {
    let t0 = std::time::Duration::ZERO;
    let mut g = Gestures::default();
    let left = hand([-0.3, -0.3, -0.3], [0.0; 3]);
    let mut out = Vec::new();
    for i in 0..90u32 {
        let t = i as f32 * TICK;
        let mut hands = [left, hand([0.3, -0.3, -0.3], [0.0; 3])];
        let mut grip = false;
        match i {
            // The right hand thrusts forward at 3 m/s for 0.3 s.
            10..=19 => {
                hands[1] = hand(
                    [0.3, -0.3, -0.3 - 3.0 * (i - 10) as f32 * TICK],
                    [0.0, 0.0, -3.0],
                )
            }
            // Aim down 70 degrees, then back level.
            40..=41 => hands[1] = pitched(-70.0),
            // The left hand at the gun, grip pressed from tick 60.
            60..=70 => {
                hands[0] = hand([0.25, -0.3, -0.3], [0.0; 3]);
                grip = true;
            }
            _ => {}
        }
        let f = g.step(&hands, grip, t0 + std::time::Duration::from_secs_f32(t));
        if f.melee || f.reload {
            out.push((i, f.melee, f.reload));
        }
    }
    out
}

#[test]
fn the_stock_gesture_ticks_are_pinned() {
    let got = gesture_ticks();
    assert_eq!(got, PINNED_GESTURES, "PIN gestures {got:?}");
}

const PINNED_GESTURES: &[(u32, bool, bool)] =
    &[(12, true, false), (42, false, true), (60, false, true)];
