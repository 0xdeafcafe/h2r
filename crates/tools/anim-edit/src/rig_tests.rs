//! Chains, limits and a followed bone on an invented tail: a root, six
//! joints a unit apart along x, and a box beside it.
use super::*;
use crate::{Bone, ClipEdit, Operation, Source};

const TIP: usize = 6;
const BOX: usize = 7;

fn skeleton() -> (Vec<Node>, Vec<NodeDefault>) {
    let mut bones = vec![("root".to_owned(), -1i16, [0.0; 3])];
    bones.extend((0..6).map(|i| (format!("tail{i}"), i as i16, [f32::from(i > 0), 0.0, 0.0])));
    bones.push(("box".to_owned(), 0, [2.0, 2.0, 0.0]));
    let nodes = bones
        .iter()
        .map(|b| Node {
            name: Some(b.0.clone()),
            parent: b.1,
        })
        .collect();
    let rest = bones
        .iter()
        .map(|b| NodeDefault {
            parent: b.1,
            translation: b.2,
            rotation: IDENTITY,
            scale: 1.0,
        })
        .collect();
    (nodes, rest)
}

fn turn(axis: usize, degrees: f32) -> [f32; 4] {
    let mut along = [0.0; 3];
    along[axis] = 1.0;
    turn_about(along, degrees.to_radians())
}

fn clip() -> AnimDoc {
    AnimDoc::new("sway".into(), 21, skeleton().0).unwrap()
}

/// A clip whose box slides along x and turns.
fn carried() -> AnimDoc {
    let mut doc = clip();
    for (f, x) in [(0, 2.0), (20, 3.0)] {
        doc.set_key(BOX, Kind::Translation, f, [x, 2.0, 0.0, 0.0], None)
            .unwrap();
    }
    for (f, d) in [(0, 0.0), (20, 60.0)] {
        doc.set_key(BOX, Kind::Rotation, f, turn(2, d), None)
            .unwrap();
    }
    doc
}

fn placed(doc: &AnimDoc, body: &Body) -> Vec<Vec<([f32; 4], [f32; 3])>> {
    worn(doc, body)
        .unwrap()
        .iter()
        .map(|l| ik::world(doc.nodes(), l))
        .collect()
}

fn away(a: [f32; 3], b: [f32; 3]) -> f32 {
    len(sub(a, b))
}

fn degrees_apart(a: [f32; 4], b: [f32; 4]) -> f32 {
    let q = hamilton(conj(a), b);
    2.0 * len([q[0], q[1], q[2]]).atan2(q[3].abs()).to_degrees()
}

fn reach_for(at: [f32; 3]) -> ClipEdit {
    ClipEdit::Reach {
        bone: Bone::Number(TIP),
        start: Some(Bone::Name("Tail0".into())),
        at,
        on: None,
        pole: None,
        weight: 1.0,
        from: None,
        to: None,
        ease: 0,
    }
}

#[test]
fn a_long_chain_reaches_with_its_bend_toward_the_pole() {
    let (_, rest) = skeleton();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    for (pole, side) in [([1.0, 0.0, 9.0], 1.0), ([1.0, 0.0, -9.0], -1.0)] {
        let mut doc = clip();
        let mut edit = reach_for([3.0, 0.0, 0.0]);
        let ClipEdit::Reach { pole: p, .. } = &mut edit else {
            unreachable!()
        };
        *p = Some(pole);
        let done = doc.edit(&[edit], Some(&on)).unwrap();
        assert_eq!(done.words, ["Reach with tail5 over frames 0 to 20"]);
        let w = &placed(&doc, &on)[7];
        assert!(away(w[TIP].1, [3.0, 0.0, 0.0]) < 0.02, "{:?}", w[TIP].1);
        assert!(
            degrees_apart(w[TIP].0, IDENTITY) < 0.1,
            "the tip keeps its turn"
        );
        for b in 2..TIP {
            assert!(
                w[b].1[2] * side > 0.1,
                "bone {b} is on the pole's side: {:?}",
                w[b].1
            );
            assert!(w[b].1[1].abs() < 0.02);
        }
        // Still through the clip, so one key a bone.
        assert!((1..=TIP).all(|b| doc.keys(b, Kind::Rotation).len() == 1));
        assert!(doc.undo() && doc.channels().count() == 0);
    }
}

#[test]
fn a_point_too_far_is_said_and_a_wrong_chain_refused() {
    let (_, rest) = skeleton();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let mut doc = clip();
    let done = doc.edit(&[reach_for([0.0, 0.0, 7.0])], Some(&on)).unwrap();
    assert!(
        done.words[0].ends_with(", 2.000 short at most"),
        "{:?}",
        done.words
    );
    let mut doc = clip();
    let with = |change: &dyn Fn(&mut Bone, &mut Option<Bone>, &mut Option<Bone>)| {
        let mut edit = reach_for([1.0, 0.0, 0.0]);
        let ClipEdit::Reach {
            bone, start, on, ..
        } = &mut edit
        else {
            unreachable!()
        };
        change(bone, start, on);
        edit
    };
    for (edit, why) in [
        (with(&|_, start, _| *start = None), "ends no arm or leg"),
        (
            with(&|_, start, _| *start = Some(Bone::Number(BOX))),
            "is not above",
        ),
        (
            with(&|bone, _, _| *bone = Bone::Number(1)),
            "at least two bones",
        ),
        (
            with(&|_, _, on| *on = Some(Bone::Number(4))),
            "moves with the chain",
        ),
    ] {
        let refused = doc.edit(&[edit], Some(&on)).unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
    assert!(!doc.can_undo());
}

/// On a base clip and on an overlay, whose keys are changes from rest.
#[test]
fn a_hand_stays_on_what_moves_and_comes_and_goes_smoothly() {
    let (_, rest) = skeleton();
    let grip = [0.0, 0.0, 0.5];
    for overlay in [false, true] {
        let on = Body {
            rest: &rest,
            overlay,
        };
        let mut doc = if overlay {
            let mut doc = clip();
            doc.set_key(BOX, Kind::Translation, 0, [0.0; 4], None)
                .unwrap();
            doc.set_key(BOX, Kind::Translation, 20, [1.0, 0.0, 0.0, 0.0], None)
                .unwrap();
            doc
        } else {
            carried()
        };
        let before = placed(&doc, &on);
        let mut edit = reach_for(grip);
        let ClipEdit::Reach {
            on: held,
            from,
            to,
            ease,
            ..
        } = &mut edit
        else {
            unreachable!()
        };
        (*held, *from, *to, *ease) = (Some(Bone::Name("box".into())), Some(8), Some(14), 3);
        doc.edit(&[edit], Some(&on)).unwrap();
        let after = placed(&doc, &on);
        for (f, (now, was)) in after.iter().zip(&before).enumerate() {
            let (turn, at) = now[BOX];
            let hand = add(at, rotate(turn, grip));
            match f {
                8..=14 => assert!(
                    away(now[TIP].1, hand) < 0.02,
                    "{f}: {:?}, not {hand:?}",
                    now[TIP].1
                ),
                0..=4 | 18.. => assert!(away(now[TIP].1, was[TIP].1) < 0.02, "{f} is left alone"),
                // It comes on and goes off a step at a time.
                _ => {}
            }
        }
        let far = away(after[8][TIP].1, before[8][TIP].1);
        for f in 5..=8 {
            let step = away(after[f][TIP].1, after[f - 1][TIP].1);
            assert!(step > 0.01 && step < 0.8 * far, "{f}: {step} of {far}");
        }
    }
}

#[test]
fn half_a_weight_goes_half_the_way() {
    let (_, rest) = skeleton();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let turned = |weight: f32| {
        let mut doc = clip();
        let mut edit = reach_for([0.0, 0.0, 5.0]);
        let ClipEdit::Reach { weight: w, .. } = &mut edit else {
            unreachable!()
        };
        *w = weight;
        doc.edit(&[edit], Some(&on)).unwrap();
        degrees_apart(IDENTITY, doc.keys(1, Kind::Rotation)[0].value)
    };
    assert!((turned(1.0) - 90.0).abs() < 1.0, "{}", turned(1.0));
    assert!((turned(0.5) - 45.0).abs() < 1.0, "{}", turned(0.5));
}

#[test]
fn a_joint_turns_no_further_than_its_limit() {
    let x = [1.0, 0.0, 0.0];
    let ball = Limit::Cone {
        swing: 30.0,
        twist: [-10.0, 20.0],
    };
    let lean = |d| turn(2, d);
    let inside = hamilton(lean(25.0), turn(0, 15.0));
    assert_eq!(ball.keep(x, inside), inside);
    let kept = ball.keep(x, hamilton(lean(50.0), turn(0, 40.0)));
    assert!(
        degrees_apart(kept, hamilton(lean(30.0), turn(0, 20.0))) < 0.05,
        "{kept:?}"
    );
    let kept = ball.keep(x, hamilton(lean(-50.0), turn(0, -40.0)));
    assert!(
        degrees_apart(kept, hamilton(lean(-30.0), turn(0, -10.0))) < 0.05,
        "{kept:?}"
    );
    // A turn and its negative are one turn.
    let knee = Limit::Hinge {
        axis: [0.0, 2.0, 0.0],
        range: [0.0, 140.0],
    };
    for sign in [1.0, -1.0] {
        let kept = knee.keep(x, turn(1, 170.0).map(|v| v * sign));
        assert!(degrees_apart(kept, turn(1, 140.0)) < 0.05, "{kept:?}");
        let kept = knee.keep(x, turn(1, -20.0).map(|v| v * sign));
        assert!(degrees_apart(kept, IDENTITY) < 0.05, "{kept:?}");
    }
    for bad in [
        Limit::Cone {
            swing: 200.0,
            twist: [0.0, 0.0],
        },
        Limit::Cone {
            swing: 20.0,
            twist: [10.0, 0.0],
        },
        Limit::Hinge {
            axis: [0.0; 3],
            range: [0.0, 1.0],
        },
        Limit::Hinge {
            axis: x,
            range: [f32::NAN, 1.0],
        },
    ] {
        assert!(bad.check().is_err(), "{bad:?}");
    }
}

#[test]
fn a_reach_stays_inside_the_limits() {
    let (_, rest) = skeleton();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let hinges = |most: f32| -> Vec<ClipEdit> {
        let limit = Limit::Hinge {
            axis: [0.0, 1.0, 0.0],
            range: [-most, most],
        };
        (1..TIP)
            .map(|b| ClipEdit::Limit {
                bone: Bone::Number(b),
                limit: Some(limit),
            })
            .collect()
    };
    let inside = |doc: &AnimDoc, most: f32| {
        for b in 1..TIP {
            let q = doc.value_at(b, Kind::Rotation, 0.0).unwrap_or(IDENTITY);
            assert!(
                q[0].abs() < 1e-3 && q[2].abs() < 1e-3,
                "{b} is on its hinge: {q:?}"
            );
            assert!(degrees_apart(IDENTITY, q) < most + 0.1, "{b}: {q:?}");
        }
    };
    let mut doc = clip();
    doc.edit(&hinges(70.0), None).unwrap();
    assert_eq!(doc.limits().len(), 5);
    let goal = [3.0, 0.0, 2.0];
    doc.edit(&[reach_for(goal)], Some(&on)).unwrap();
    inside(&doc, 70.0);
    assert!(away(placed(&doc, &on)[0][TIP].1, goal) < 0.05);
    // Ten degrees a joint cannot bring it round, and it stops there.
    let mut doc = clip();
    doc.edit(&hinges(10.0), None).unwrap();
    let done = doc.edit(&[reach_for([0.0, 0.0, 4.0])], Some(&on)).unwrap();
    assert!(done.words[0].contains("short"), "{:?}", done.words);
    inside(&doc, 10.0);
}

#[test]
fn a_joint_past_its_limit_is_found_at_its_furthest() {
    let (_, rest) = skeleton();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let mut doc = clip();
    for (f, d) in [(0, 0.0), (20, 80.0)] {
        doc.set_key(2, Kind::Rotation, f, turn(2, d), None).unwrap();
    }
    assert!(past_limits(&doc, &on).unwrap().is_empty(), "no limits yet");
    let edits: Vec<ClipEdit> = serde_yaml_ng::from_str(
        "[{do: limit, bone: tail1, limit: {kind: cone, swing: 40, twist: [-5, 5]}}]",
    )
    .unwrap();
    doc.edit(&edits, Some(&on)).unwrap();
    let past = past_limits(&doc, &on).unwrap();
    assert_eq!(past.len(), 1, "{past:?}");
    assert_eq!((past[0].bone, past[0].frame), (2, 20));
    assert!((past[0].by - 40.0).abs() < 0.2, "{}", past[0].by);
}

#[test]
fn joints_past_their_limits_come_back_and_a_source_keeps_them() {
    let (_, rest) = skeleton();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let mut doc = clip();
    for (f, d) in [(0, 0.0), (20, 80.0)] {
        doc.set_key(2, Kind::Rotation, f, turn(2, d), None).unwrap();
    }
    let at = |doc: &AnimDoc, f: f32| {
        degrees_apart(IDENTITY, doc.value_at(2, Kind::Rotation, f).unwrap())
    };
    let was = at(&doc, 5.0);
    let edits: Vec<ClipEdit> = serde_yaml_ng::from_str(
        "[{do: limit, bone: tail1, limit: {kind: cone, swing: 40, twist: [-5, 5]}}, {do: keep_limits}]",
    )
    .unwrap();
    let done = doc.edit(&edits, Some(&on)).unwrap();
    assert_eq!(
        done.words,
        ["Limit tail1", "Bring 1 joints inside their limits"]
    );
    assert!(
        (at(&doc, 5.0) - was).abs() < 0.1,
        "inside, it plays as it did"
    );
    assert!((at(&doc, 20.0) - 40.0).abs() < 0.1);

    let operation = Operation::Replace {
        animation: "sway".into(),
    };
    let source = Source::from_doc("a\\graph".into(), operation, &doc);
    let read = Source::parse(source.to_yaml().unwrap().as_bytes()).unwrap();
    assert_eq!(read, source);
    assert_eq!(read.doc().unwrap().limits(), doc.limits());
    let mut bad = source;
    bad.limits[0].node = 40;
    assert!(bad.doc().unwrap_err().contains("node 40"));

    doc.edit(
        &[ClipEdit::Limit {
            bone: Bone::Number(2),
            limit: None,
        }],
        None,
    )
    .unwrap();
    assert!(doc.limits().is_empty());
    assert!(doc.undo() && doc.limits().len() == 1);
    assert!(doc.undo() && doc.limits().is_empty());
    assert!((at(&doc, 20.0) - 80.0).abs() < 0.1);
}

#[test]
fn a_bone_follows_another_for_a_while() {
    let (_, rest) = skeleton();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let mut doc = carried();
    // Its own parent sways under it.
    for (f, d) in [(0, 0.0), (10, 30.0), (20, -30.0)] {
        doc.set_key(1, Kind::Rotation, f, turn(1, d), None).unwrap();
    }
    let before = placed(&doc, &on);
    let follow = |bone, of| ClipEdit::Follow {
        bone: Bone::Number(bone),
        of: Bone::Number(of),
        from: 5,
        to: 12,
        ease: 3,
    };
    let done = doc.edit(&[follow(3, BOX)], Some(&on)).unwrap();
    assert_eq!(done.words, ["tail2 follows box over frames 5 to 12"]);
    let after = placed(&doc, &on);
    let seen = |w: &[([f32; 4], [f32; 3])]| {
        let back = conj(w[BOX].0);
        (hamilton(back, w[3].0), rotate(back, sub(w[3].1, w[BOX].1)))
    };
    let held = seen(&before[5]);
    for f in 5..=12 {
        let now = seen(&after[f]);
        assert!(
            away(now.1, held.1) < 0.01 && degrees_apart(now.0, held.0) < 0.2,
            "{f}: {now:?}, not {held:?}"
        );
    }
    for f in [0, 4, 16, 20] {
        assert!(
            away(after[f][3].1, before[f][3].1) < 0.01,
            "{f} is left alone"
        );
    }
    assert!(
        doc.edit(&[follow(1, 4)], Some(&on))
            .unwrap_err()
            .contains("cannot be followed")
    );
}
