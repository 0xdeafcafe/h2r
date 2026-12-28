use key_curves::mouth::Shape;
use key_curves::{Ease, Keyed};

use crate::doc::Cinematic;
use crate::play::Player;
use crate::timeline::*;
use crate::timeline_tests::{add, blank, mouth, ramp, travel};
use crate::walk::{Mouth, Pose, Walk};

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
        anchor: None,
    })
}

fn go(from: Vec3, to: Vec3, ticks: f64) -> What {
    What::Move(Move {
        travel: travel(from, to, ticks),
        yaw: None,
    })
}

/// A mouth that opens over `ticks`.
fn talk(ticks: f64) -> What {
    What::Face(Face {
        mouth: Some(mouth(Shape::Open, ramp(0.0, 1.0, ticks))),
        expression: None,
    })
}

/// How open the mouth is at a step.
fn open(walk: &Walk, step: usize) -> f64 {
    walk.steps[step].mouth.get(Shape::Open)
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
    assert!(walk.plays[0].looped && !walk.stands);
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
fn a_mouth_moves_on_the_way() {
    let doc = with(|l| {
        add(l, MAIN, 0, 40, body("walk", true));
        add(l, MAIN, 10, 20, go([0.0; 3], [4.0, 0.0, 0.0], 20.0));
        add(l, MAIN, 15, 10, talk(10.0));
    });
    let walk = &only(&doc);
    assert_eq!(walk.face.as_deref(), Some("chief_object"));
    for (step, want) in [(0, 0.0), (5, 0.0), (10, 0.5), (14, 0.9), (15, 0.0)] {
        let made = open(walk, step);
        assert!(
            (made - want).abs() < 1e-9,
            "step {step}: {made}, want {want}"
        );
    }
    assert!(doc.compiled().limits.iter().all(|l| !l.lost));
}

#[test]
fn a_mouth_moves_where_the_actor_stands() {
    let doc = with(|l| {
        add(l, MAIN, 0, 20, body("walk", true));
        add(l, MAIN, 20, 20, body("stop", false));
        add(l, MAIN, 60, 20, body("wave", false));
        add(l, MAIN, 15, 10, talk(10.0));
    });
    let walk = &only(&doc);
    // All of what the body does in one go, so that the walk doesn't start
    // over where the mouth does. The wave is by itself.
    assert_eq!(walk.steps.len(), 43);
    assert!(
        walk.steps
            .iter()
            .all(|s| s.position == [0.0; 3] && s.yaw == 0.0)
    );
    assert_eq!(poses(walk, 10), [("walk", 10.0, 1.0)]);
    assert_eq!(poses(walk, 25), [("stop", 5.0, 1.0)]);
    let clips = [10, 25].map(|step| walk.steps[step].poses[0].clip);
    assert_eq!((walk.stands, clips), (true, [0, 1]));
    let made = open(walk, 20);
    assert!((made - 0.5).abs() < 1e-9, "{made}, want 0.5");
    assert_eq!(walk.face.as_deref(), Some("chief_object"));

    let out = doc.compiled();
    let count = |call: &str| out.source.matches(call).count();
    assert_eq!(count("(object_teleport "), 1, "only to its place");
    assert_eq!(count("\"walk\""), 1, "{}", out.source);
    assert_eq!(count("\"stop\""), 0, "{}", out.source);
    assert_eq!(count("\"wave\""), 1, "{}", out.source);
    assert_eq!(count("(unit_stop_custom_animation "), 2);
    assert!(out.limits.iter().all(|l| l.kind != Some(Kind::Face)));
}

#[test]
fn an_actor_who_goes_and_then_stands_talks_through_both() {
    let doc = with(|l| {
        add(l, MAIN, 0, 40, body("walk", true));
        add(l, MAIN, 0, 20, go([0.0; 3], [4.0, 0.0, 0.0], 20.0));
        add(l, MAIN, 10, 20, talk(20.0));
    });
    let made = walks(&doc);
    assert_eq!(made.len(), 2);
    assert!((open(&made[0], 19) - 0.45).abs() < 1e-9);
    assert!((open(&made[1], 0) - 0.5).abs() < 1e-9);
    // The feet go on from where they were.
    assert_eq!(poses(&made[1], 0), [("walk", 20.0, 1.0)]);
    near(made[1].steps[5].position, [0.0; 3]);
}

#[test]
fn a_mouth_with_nothing_under_it_stays_shut_and_says_so() {
    let said = |doc: &Cinematic| -> Vec<bool> {
        let limits = doc.compiled().limits;
        let face = limits.iter().filter(|l| l.kind == Some(Kind::Face));
        face.map(|l| l.lost).collect()
    };
    let alone = with(|l| {
        add(l, MAIN, 0, 10, talk(10.0));
    });
    assert!(walks(&alone).is_empty());
    assert_eq!(said(&alone), [true]);
    let part = with(|l| {
        add(l, MAIN, 5, 20, body("walk", true));
        add(l, MAIN, 0, 10, talk(10.0));
    });
    assert_eq!(said(&part), [false]);
    let long = with(|l| {
        add(l, MAIN, 0, 40_000, body("walk", true));
        add(l, MAIN, 0, 10, talk(10.0));
    });
    assert!(walks(&long).is_empty());
    assert_eq!(said(&long), [true]);
    // A mouth without a shape does nothing, so nothing is lost.
    let empty = with(|l| {
        let what = What::Face(Face {
            mouth: Some(Default::default()),
            expression: None,
        });
        add(l, MAIN, 0, 10, what);
    });
    assert!(said(&empty).is_empty());
}

#[test]
fn over_a_line_the_face_clip_has_the_say() {
    let line = || {
        What::Dialogue(Line {
            sound: r"sound\lake\hello".into(),
            speaker: Some("chief".into()),
            subtitle: String::new(),
        })
    };
    let doc = with(|l| {
        add(l, MAIN, 0, 60, body("walk", true));
        add(l, MAIN, 10, 20, line());
        add(l, MAIN, 10, 15, talk(15.0));
        add(l, MAIN, 40, 10, line());
        add(l, MAIN, 45, 15, talk(15.0));
        add(l, MAIN, 60, 10, line());
    });
    let says = Player::new(&doc).unwrap().says();
    let told: Vec<_> = says
        .iter()
        .map(|s| (s.face(), s.laid.clone(), s.shut))
        .collect();
    // The third has nothing over it, and is in no list.
    assert_eq!(told, [(true, vec![(10, 25)], 5), (true, vec![(45, 50)], 5)]);
    let out = doc.compiled();
    // One copy for both lines, and the sound itself for the third.
    assert_eq!(out.quiet.len(), 1);
    let (tag, of) = (&out.quiet[0].tag, &out.quiet[0].of);
    assert_eq!(
        (tag.as_str(), of.as_str()),
        (r"cinematics\test\hello", r"sound\lake\hello")
    );
    let count = |path: &str| out.source.matches(path).count();
    assert_eq!(count(r"cinematics\\test\\hello"), 2, "{}", out.source);
    assert_eq!(count(r"sound\\lake\\hello"), 1, "{}", out.source);
    let lines = || out.limits.iter().filter(|l| l.kind == Some(Kind::Dialogue));
    assert_eq!(lines().filter(|l| l.why.contains("stays shut")).count(), 2);
}

#[test]
fn a_mouth_at_a_time_is_the_builds() {
    let doc = with(|l| {
        add(l, MAIN, 0, 30, body("walk", true));
        let line = Line {
            sound: "hello".into(),
            speaker: Some("chief".into()),
            subtitle: String::new(),
        };
        add(l, MAIN, 10, 10, What::Dialogue(line.clone()));
        add(l, MAIN, 10, 5, talk(5.0));
        add(l, MAIN, 40, 10, What::Dialogue(line)).from = 2.0;
        add(l, MAIN, 40, 10, talk(10.0));
    });
    let player = Player::new(&doc).unwrap();
    let at = |t: f64| player.mouths(t).remove(0);
    assert_eq!(at(5.0), Mouth::Shut);
    let Mouth::Shapes(shapes) = at(12.0) else {
        panic!("the clip's");
    };
    assert!((shapes.get(Shape::Open) - 0.4).abs() < 1e-9, "{shapes:?}");
    assert_eq!(at(17.0), Mouth::Shut, "the clip has the say in the line");
    // Nobody does anything there for the clip to be laid over.
    let Mouth::Sound { sound, time, .. } = at(43.0) else {
        panic!("the sound's");
    };
    assert_eq!((sound.as_str(), time), ("hello", 5.0));
    assert_eq!(at(55.0), Mouth::Shut);
}

#[test]
fn a_face_clip_that_moves_nothing_leaves_the_line_its_mouth() {
    let line = What::Dialogue(Line {
        sound: r"sound\lake\hello".into(),
        speaker: Some("chief".into()),
        subtitle: String::new(),
    });
    let doc = with(|l| {
        add(l, MAIN, 0, 20, line);
        add(l, MAIN, 0, 20, talk(20.0));
    });
    let says = Player::new(&doc).unwrap().says();
    assert_eq!(says.len(), 1);
    assert_eq!((says[0].face(), says[0].shut), (false, 20));
    assert_eq!(says[0].faces.len(), 1);
    assert!(doc.compiled().quiet.is_empty());
}

#[test]
fn two_who_do_the_same_have_their_own_faces() {
    let doc = with(|l| {
        l.cast.push(Actor {
            name: "sarge".into(),
            object: "sarge_object".into(),
            tag: None,
            position: [0.0; 3],
            yaw: 0.0,
        });
        for who in ["chief", "sarge"] {
            for what in [body("walk", true), talk(10.0)] {
                add(l, MAIN, 0, 10, what);
                l.main.tracks.last_mut().unwrap().actor = Some(who.into());
            }
        }
    });
    let made = walks(&doc);
    let faces: Vec<_> = made.iter().map(|w| w.face.as_deref()).collect();
    assert_eq!(faces, [Some("chief_object"), Some("sarge_object")]);
    assert_eq!(made[0].steps, made[1].steps);
    assert_ne!(made[0].graph, made[1].graph);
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
