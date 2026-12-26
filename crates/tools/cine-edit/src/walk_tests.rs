use key_curves::{Ease, Keyed};

use crate::doc::Cinematic;
use crate::timeline::*;
use crate::timeline_tests::{add, blank, travel};
use crate::walk::{Pose, Walk};

fn with(build: impl FnOnce(&mut Timeline)) -> Cinematic {
    let mut doc = blank();
    build(doc.timeline.as_mut().unwrap());
    doc.check().unwrap();
    doc
}

fn body(animation: &str, looped: bool) -> What {
    What::Body(Body::Animation {
        graph: r"objects\chief".into(),
        animation: animation.into(),
        looped,
    })
}

fn go(from: Vec3, to: Vec3, ticks: f64) -> What {
    What::Move(Move {
        travel: travel(from, to, ticks),
        yaw: None,
    })
}

fn walks(doc: &Cinematic) -> Vec<Walk> {
    doc.compiled().walks
}

fn only(doc: &Cinematic) -> Walk {
    let mut walks = walks(doc);
    assert_eq!(walks.len(), 1);
    walks.remove(0)
}

/// Of a step's poses, the animation, the frame and the weight.
fn poses(walk: &Walk, step: usize) -> Vec<(&str, f64, f64)> {
    walk.steps[step]
        .poses
        .iter()
        .map(|p: &Pose| (walk.plays[p.play].animation.as_str(), p.frame, p.weight))
        .collect()
}

fn near(made: Vec3, want: Vec3) {
    for (a, b) in made.iter().zip(&want) {
        assert!((a - b).abs() < 1e-5, "{made:?}, want {want:?} within 1e-5");
    }
}

#[test]
fn a_walk_is_measured_from_its_first_step() {
    // Along y, so an actor who faces that way goes along its own x.
    let doc = with(|l| {
        add(l, MAIN, 0, 40, body("walk", true));
        add(l, MAIN, 10, 20, go([3.0, 1.0, 0.5], [3.0, 5.0, 0.5], 20.0));
    });
    let walk = &only(&doc);
    assert_eq!(walk.graph, r"cinematics\test\chief_walk");
    assert_eq!(walk.plays.len(), 1);
    assert!(walk.plays[0].looped);
    // 20 ticks have 21 places, and two spare frames stay at the last.
    assert_eq!(walk.steps.len(), 23);
    near(walk.steps[0].position, [0.0; 3]);
    near(walk.steps[20].position, [4.0, 0.0, 0.0]);
    near(walk.steps[22].position, [4.0, 0.0, 0.0]);
    assert!(walk.steps.iter().all(|s| s.yaw.abs() < 1e-6));
    assert_eq!(poses(walk, 0), [("walk", 10.0, 1.0)]);
    assert_eq!(poses(walk, 20), [("walk", 30.0, 1.0)]);
}

#[test]
fn a_turn_is_measured_from_the_first_one() {
    let doc = with(|l| {
        add(l, MAIN, 0, 10, body("walk", true));
        let what = What::Move(Move {
            travel: travel([0.0; 3], [2.0, 0.0, 0.0], 10.0),
            yaw: Some(Keyed::Fixed(std::f64::consts::FRAC_PI_2)),
        });
        add(l, MAIN, 0, 10, what);
    });
    let walk = &only(&doc);
    // Facing y while going along x is a step to the right.
    near(walk.steps[10].position, [0.0, -2.0, 0.0]);
    assert!(walk.steps[10].yaw.abs() < 1e-9);
}

#[test]
fn one_animation_blends_into_the_next_on_the_way() {
    let doc = with(|l| {
        add(l, MAIN, 0, 10, body("walk", true));
        let clip = add(l, MAIN, 10, 10, body("stop", false));
        clip.fade_in = Fade {
            ticks: 4,
            ease: Ease::Linear,
        };
        add(l, MAIN, 0, 30, go([0.0; 3], [3.0, 0.0, 0.0], 30.0));
    });
    let walk = &only(&doc);
    assert_eq!(poses(walk, 9), [("walk", 9.0, 1.0)]);
    // The walk stays where it ended while the other one comes in over it.
    assert_eq!(poses(walk, 12), [("walk", 10.0, 1.0), ("stop", 2.0, 0.5)]);
    assert_eq!(poses(walk, 14), [("stop", 4.0, 1.0)]);
    // And that one stays at its end for the rest of the way.
    assert_eq!(poses(walk, 25), [("stop", 10.0, 1.0)]);
}

#[test]
fn a_way_ends_where_the_next_one_starts() {
    let doc = with(|l| {
        add(l, MAIN, 0, 60, body("walk", true));
        add(l, MAIN, 0, 40, go([0.0; 3], [4.0, 0.0, 0.0], 40.0));
        add(l, MAIN, 10, 20, go([8.0, 0.0, 0.0], [9.0, 0.0, 0.0], 20.0));
    });
    let made = walks(&doc);
    let lengths: Vec<usize> = made.iter().map(|w| w.steps.len()).collect();
    assert_eq!(lengths, [13, 23]);
    assert_eq!(made[1].graph, r"cinematics\test\chief_walk_2");
    near(made[0].steps[10].position, [1.0, 0.0, 0.0]);
    near(made[1].steps[0].position, [0.0; 3]);
}

#[test]
fn a_way_with_nothing_for_the_body_makes_no_animation() {
    let doc = with(|l| {
        add(l, MAIN, 5, 10, go([0.0; 3], [4.0, 0.0, 0.0], 10.0));
    });
    let out = doc.compiled();
    assert!(out.walks.is_empty());
    let teleports = out.source.matches("(object_teleport ").count();
    assert_eq!(teleports, 3, "its place, the start and the end");
    assert!(
        out.limits
            .iter()
            .any(|l| l.lost && l.kind == Some(Kind::Move))
    );
}
