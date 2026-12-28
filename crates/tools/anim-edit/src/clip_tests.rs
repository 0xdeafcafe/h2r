use key_curves::{Curve, Ease, Keyed};
use tags::anim_keys::{Kind, distance};
use tags::anim_sample::NodeDefault;

use crate::fit::near;
use crate::turn::{IDENTITY, unit};
use crate::*;

fn turn(axis: usize, degrees: f32) -> [f32; 4] {
    let (s, c) = (degrees.to_radians() / 2.0).sin_cos();
    let mut q = [0.0, 0.0, 0.0, c];
    q[axis] = s;
    q
}

/// Invented hips on two legs, a unit to the knee and a unit to the ankle,
/// the knees a little bent forward.
fn body() -> (Vec<Node>, Vec<NodeDefault>) {
    let bones = [
        ("hips", -1, [0.0, 0.0, 1.9], IDENTITY),
        ("l_thigh", 0, [0.0, 0.2, 0.0], turn(1, 80.0)),
        ("l_calf", 1, [1.0, 0.0, 0.0], turn(1, 20.0)),
        ("l_foot", 2, [1.0, 0.0, 0.0], turn(1, -100.0)),
        ("r_thigh", 0, [0.0, -0.2, 0.0], turn(1, 80.0)),
        ("r_calf", 4, [1.0, 0.0, 0.0], turn(1, 20.0)),
        ("r_foot", 5, [1.0, 0.0, 0.0], turn(1, -100.0)),
    ];
    let nodes = bones
        .iter()
        .map(|b| Node {
            name: Some(b.0.into()),
            parent: b.1,
        })
        .collect();
    let rest = bones
        .iter()
        .map(|b| NodeDefault {
            parent: b.1,
            translation: b.2,
            rotation: b.3,
            scale: 1.0,
        })
        .collect();
    (nodes, rest)
}

fn clip(frames: usize) -> AnimDoc {
    AnimDoc::new("walk".into(), frames, body().0).unwrap()
}

fn key(frame: usize, value: [f32; 4], interp: Interp, tangent: [f32; 4]) -> Key {
    Key {
        frame,
        value,
        interp,
        tangent,
    }
}

/// A clip that turns a thigh and moves the hips, on curves.
fn moving() -> AnimDoc {
    let mut doc = clip(31);
    let thigh = [(0, 60.0), (10, 95.0), (20, 70.0), (30, 60.0)];
    let thigh = thigh.map(|(f, d)| key(f, turn(1, d), Interp::Smooth, [0.0; 4]));
    doc.replace_keys(1, Kind::Rotation, thigh.to_vec(), None)
        .unwrap();
    let hips = vec![
        key(
            0,
            [0.0, 0.0, 1.9, 0.0],
            Interp::Smooth,
            [0.02, 0.0, 0.01, 0.0],
        ),
        key(
            15,
            [0.5, 0.0, 1.95, 0.0],
            Interp::Linear,
            [0.05, 0.0, 0.0, 0.0],
        ),
        key(30, [1.0, 0.1, 1.9, 0.0], Interp::Linear, [0.0; 4]),
    ];
    doc.replace_keys(0, Kind::Translation, hips, None).unwrap();
    doc
}

/// Every channel of `new` at frame `f` is `old`'s at `source[f]`, give or
/// take what a few edits upon each other may be off by.
fn plays(new: &AnimDoc, old: &AnimDoc, source: &[f64]) {
    assert_eq!(new.frames(), source.len());
    for (node, kind, _) in old.channels() {
        for (f, t) in source.iter().enumerate() {
            let (a, b) = (
                new.value_at(node, kind, f as f32).unwrap(),
                old.value_at(node, kind, *t as f32).unwrap(),
            );
            assert!(
                distance(kind, a, b) < 1e-3,
                "bone {node} {} at {f}: {a:?}, not {b:?}",
                kind.name()
            );
        }
    }
}

fn edit(doc: &mut AnimDoc, yaml: &str) -> Result<Outcome, String> {
    let edits: Vec<ClipEdit> = serde_yaml_ng::from_str(yaml).unwrap();
    doc.edit(&edits, None)
}

#[test]
fn time_edits_play_the_old_frames_and_undo_as_one_step() {
    for (yaml, frames) in [
        ("[{do: insert, at: 12, frames: 5}]", 36),
        ("[{do: cut, from: 4, to: 9}]", 25),
        ("[{do: trim, from: 5, to: 24}]", 20),
        ("[{do: retime, frames: 61}]", 61),
        ("[{do: retime, frames: 12}]", 12),
        ("[{do: retime, frames: 5, from: 10, to: 20}]", 25),
        ("[{do: reverse}]", 31),
        (
            "[{do: warp, map: {keys: [{at: 0, value: 0, ease: ease_in_out}, {at: 40, value: 30}]}}]",
            41,
        ),
        (
            "[{do: cut, from: 0, to: 4}, {do: reverse}, {do: insert, at: 0, frames: 2}]",
            28,
        ),
    ] {
        let old = moving();
        let mut doc = moving();
        let done = edit(&mut doc, yaml).unwrap();
        assert!(done.changed, "{yaml}");
        assert_eq!(doc.frames(), frames, "{yaml}");
        plays(&doc, &old, &done.source);
        assert!(doc.undo());
        assert_eq!(doc.frames(), 31);
        assert_eq!(doc.keys(1, Kind::Rotation), old.keys(1, Kind::Rotation));
        assert!(doc.redo());
        assert_eq!(doc.frames(), frames);
    }
}

#[test]
fn a_time_edit_keeps_the_keys_it_can() {
    let mut doc = moving();
    edit(&mut doc, "[{do: retime, frames: 61}]").unwrap();
    let keys = doc.keys(0, Kind::Translation);
    assert_eq!(
        keys.iter().map(|k| k.frame).collect::<Vec<_>>(),
        [0, 30, 60]
    );
    assert_eq!(keys[0].interp, Interp::Smooth);
    assert!((keys[0].tangent[0] - 0.01).abs() < 1e-6, "half as fast");

    // A cut leaves the curves on both sides of it as they were.
    let mut doc = moving();
    edit(&mut doc, "[{do: cut, from: 5, to: 7}]").unwrap();
    let frames: Vec<_> = doc
        .keys(0, Kind::Translation)
        .iter()
        .map(|k| k.frame)
        .collect();
    assert_eq!(frames, [0, 4, 5, 12, 27]);

    // A hold is a key at each end of it.
    let mut doc = moving();
    edit(&mut doc, "[{do: insert, at: 20, frames: 4}]").unwrap();
    let frames: Vec<_> = doc
        .keys(1, Kind::Rotation)
        .iter()
        .map(|k| k.frame)
        .collect();
    assert_eq!(frames, [0, 10, 20, 24, 34]);
}

#[test]
fn an_edit_says_where_a_frame_went() {
    let mut doc = moving();
    let done = edit(&mut doc, "[{do: cut, from: 10, to: 19}]").unwrap();
    assert_eq!(
        (done.frame_of(9), done.frame_of(14), done.frame_of(20)),
        (Some(9), None, Some(10))
    );
    let done = edit(&mut moving(), "[{do: retime, frames: 16}]").unwrap();
    assert_eq!((done.frame_of(10), done.frame_of(30)), (Some(5), Some(15)));
    let done = edit(&mut moving(), "[{do: insert, at: 10, frames: 3}]").unwrap();
    assert_eq!((done.frame_of(10), done.frame_of(11)), (Some(10), Some(14)));
}

#[test]
fn a_bad_edit_changes_nothing_and_says_which() {
    let mut doc = moving();
    let before = doc.revision();
    let why = edit(
        &mut doc,
        "[{do: trim, from: 0, to: 9}, {do: cut, from: 5, to: 12}]",
    )
    .unwrap_err();
    assert!(why.starts_with("edit 1: frames 5 to 12"), "{why}");
    assert_eq!((doc.frames(), doc.revision()), (31, before));
    assert!(
        edit(&mut doc, "[{do: cut, from: 0, to: 30}]").is_err(),
        "the whole clip"
    );
    assert!(
        edit(&mut doc, "[{do: insert, at: 0, frames: 40000}]").is_err(),
        "too long"
    );
    assert!(edit(&mut doc, "[{do: mirror}]").is_err(), "no model");
    assert!(serde_yaml_ng::from_str::<ClipEdit>("{do: reverse, frames: 3}").is_err());
    // An edit that does nothing is no step.
    let steps = doc.step_serial();
    assert!(
        !edit(&mut doc, "[{do: trim, from: 0, to: 30}]")
            .unwrap()
            .changed
    );
    assert_eq!(doc.step_serial(), steps);
}

#[test]
fn a_loop_ends_where_it_starts() {
    let old = moving();
    let mut doc = moving();
    edit(&mut doc, "[{do: loop, over: 8, travel: true}]").unwrap();
    let hips = |f| doc.value_at(0, Kind::Translation, f).unwrap();
    assert!((hips(30.0)[0] - 1.0).abs() < 1e-3, "still a stride on");
    assert!((hips(30.0)[2] - hips(0.0)[2]).abs() < 1e-3);
    let thigh = |f| doc.value_at(1, Kind::Rotation, f).unwrap();
    assert!(near(Kind::Rotation, thigh(30.0), thigh(0.0)));
    for f in 0..=22 {
        assert!(
            near(
                Kind::Rotation,
                thigh(f as f32),
                old.value_at(1, Kind::Rotation, f as f32).unwrap()
            ),
            "{f}"
        );
    }
    let mut doc = moving();
    edit(&mut doc, "[{do: loop, over: 8}]").unwrap();
    let hips = |f| doc.value_at(0, Kind::Translation, f).unwrap();
    assert!(near(Kind::Translation, hips(30.0), hips(0.0)));
}

#[test]
fn a_mirrored_clip_is_every_frame_mirrored() {
    let (nodes, rest) = body();
    let mut doc = moving();
    let sideways = unit([0.2, 0.1, 0.3, 0.9]);
    doc.replace_keys(
        2,
        Kind::Rotation,
        vec![
            key(0, turn(1, 30.0), Interp::Smooth, [0.01, 0.0, 0.0, 0.0]),
            key(30, sideways, Interp::Linear, [0.0, 0.01, 0.0, 0.0]),
        ],
        None,
    )
    .unwrap();
    let old = doc.duplicate("old".into()).unwrap();
    let worn = |doc: &AnimDoc, f: usize| -> Vec<([f32; 4], [f32; 3])> {
        let pose = doc.sample(f as f32).merged(&rest).unwrap();
        pose.nodes
            .iter()
            .map(|n| (n.rotation, n.translation))
            .collect()
    };
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    doc.edit(&[ClipEdit::Mirror {}], Some(&on)).unwrap();
    let pairs = mirror::whole_pairs(&nodes);
    for f in 0..old.frames() {
        let now = worn(&doc, f);
        for (node, kind, want) in mirror::mirror_values(&nodes, &rest, &worn(&old, f), &pairs) {
            let (r, [x, y, z]) = now[node];
            let is = if kind == Kind::Rotation {
                r
            } else {
                [x, y, z, 0.0]
            };
            assert!(
                distance(kind, is, want) < 1e-3,
                "bone {node} {} at {f}: {is:?}, not {want:?}",
                kind.name()
            );
        }
    }
    // The other leg has the keys, and back again is where it was.
    assert!(doc.keys(1, Kind::Rotation).is_empty());
    assert_eq!(doc.keys(4, Kind::Rotation).len(), 4);
    doc.edit(&[ClipEdit::Mirror {}], Some(&on)).unwrap();
    plays(&doc, &old, &(0..31).map(f64::from).collect::<Vec<_>>());
}

#[test]
fn an_overlay_mirrors_as_the_pose_it_makes() {
    let (nodes, rest) = body();
    let mut doc = clip(1);
    doc.set_key(2, Kind::Rotation, 0, unit([0.1, 0.2, -0.1, 1.0]), None)
        .unwrap();
    doc.set_key(2, Kind::Translation, 0, [0.1, 0.02, 0.0, 0.0], None)
        .unwrap();
    let worn = |doc: &AnimDoc| -> Vec<([f32; 4], [f32; 3])> {
        let mut pose = AnimDoc::new("rest".into(), 1, nodes.clone())
            .unwrap()
            .sample(0.0)
            .merged(&rest)
            .unwrap();
        pose.add_overlay(&doc.sample(0.0), 1.0).unwrap();
        pose.nodes
            .iter()
            .map(|n| (n.rotation, n.translation))
            .collect()
    };
    let want = mirror::mirror_values(&nodes, &rest, &worn(&doc), &mirror::whole_pairs(&nodes));
    doc.edit(
        &[ClipEdit::Mirror {}],
        Some(&Body {
            rest: &rest,
            overlay: true,
        }),
    )
    .unwrap();
    let now = worn(&doc);
    for (node, kind, want) in want {
        let (r, [x, y, z]) = now[node];
        let is = if kind == Kind::Rotation {
            r
        } else {
            [x, y, z, 0.0]
        };
        assert!(
            distance(kind, is, want) < 1e-3,
            "bone {node} {}: {is:?}, not {want:?}",
            kind.name()
        );
    }
}

/// Where the left foot is on `rest`.
fn foot(doc: &AnimDoc, rest: &[NodeDefault], f: usize) -> [f32; 3] {
    let pose = doc.sample(f as f32).merged(rest).unwrap();
    let local: Vec<_> = pose
        .nodes
        .iter()
        .map(|n| (n.rotation, n.translation))
        .collect();
    ik::world(doc.nodes(), &local)[3].1
}

#[test]
fn a_foot_lock_stops_a_slide() {
    let (_, rest) = body();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let mut doc = clip(31);
    // The hips drift forward over feet that should stand.
    for (f, x) in [(0, 0.0), (30, 0.3)] {
        doc.set_key(0, Kind::Translation, f, [x, 0.0, 1.9, 0.0], None)
            .unwrap();
    }
    let planted = vec![Planted {
        foot: Bone::Name("L_Foot".into()),
        from: 8,
        to: 20,
    }];
    let lock = ClipEdit::FootLock {
        planted,
        feet: Vec::new(),
        travel: [0.0; 3],
        ease: 3,
    };
    let before: Vec<_> = (0..31).map(|f| foot(&doc, &rest, f)).collect();
    let done = doc.edit(&[lock], Some(&on)).unwrap();
    assert_eq!(
        done.contacts,
        [Contact {
            foot: 3,
            from: 8,
            to: 20
        }]
    );
    let at = foot(&doc, &rest, 14);
    for f in 8..=20 {
        assert!(
            ik::len(ik::sub(foot(&doc, &rest, f), at)) < 5e-3,
            "{f}: {:?}, not {at:?}",
            foot(&doc, &rest, f)
        );
    }
    for f in [0, 4, 24, 30] {
        assert!(
            ik::len(ik::sub(foot(&doc, &rest, f), before[f])) < 5e-3,
            "{f} is left alone"
        );
    }
    assert!(doc.keys(4, Kind::Rotation).is_empty(), "the other leg too");
    assert!(doc.undo());
    assert!(doc.keys(1, Kind::Rotation).is_empty());
}

#[test]
fn footfalls_are_found_where_the_foot_is_down_and_still() {
    let (_, rest) = body();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let mut doc = clip(31);
    // The hips stand, then rise, then come down again.
    for (f, z) in [(0, 1.9), (10, 1.9), (15, 2.4), (20, 1.9), (30, 1.9)] {
        doc.set_key(0, Kind::Translation, f, [0.0, 0.0, z, 0.0], None)
            .unwrap();
    }
    let found = contacts(&doc, &on, [0.0; 3]).unwrap();
    let left: Vec<_> = found
        .iter()
        .filter(|c| c.foot == 3)
        .map(|c| (c.from, c.to))
        .collect();
    assert_eq!(left, [(0, 10), (20, 30)]);
    // Moved along by the game, the same feet slide.
    assert!(contacts(&doc, &on, [0.2, 0.0, 0.0]).unwrap().is_empty());
}

#[test]
fn a_foot_that_slides_is_found_at_its_furthest() {
    let (_, rest) = body();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    let mut doc = clip(31);
    doc.set_key(0, Kind::Translation, 0, [0.0, 0.0, 1.9, 0.0], None)
        .unwrap();
    assert!(slides(&doc, &on, [0.0; 3]).unwrap().is_empty());
    // The hips drift forward over feet that should stand.
    doc.set_key(0, Kind::Translation, 30, [0.3, 0.0, 1.9, 0.0], None)
        .unwrap();
    let found = slides(&doc, &on, [0.0; 3]).unwrap();
    let left = found.iter().find(|s| s.foot == 3).expect("the left foot");
    assert_eq!(left.frame, 30, "{found:?}");
    assert!((left.by - 0.3).abs() < 1e-3, "{}", left.by);
}

#[test]
fn a_body_with_no_leg_to_follow_has_no_feet_that_slide() {
    let (mut nodes, rest) = body();
    let on = Body {
        rest: &rest,
        overlay: false,
    };
    assert!(!feet_not_followed(&clip(31)));
    // An Elite's calf has another bone under it, and the foot under that.
    for n in [2, 5] {
        nodes[n].name = Some("horselink".into());
    }
    let doc = AnimDoc::new("walk".into(), 31, nodes.clone()).unwrap();
    assert!(slides(&doc, &on, [0.2, 0.0, 0.0]).unwrap().is_empty());
    assert!(feet_not_followed(&doc));
    assert!(contacts(&doc, &on, [0.0; 3]).is_err(), "nothing to hold still");
    // A vehicle has none at all, and nothing is said of them.
    for n in &mut nodes {
        n.name = Some("wheel".into());
    }
    let doc = AnimDoc::new("roll".into(), 31, nodes).unwrap();
    assert!(slides(&doc, &on, [0.0; 3]).unwrap().is_empty());
    assert!(!feet_not_followed(&doc));
}

fn wave() -> AnimDoc {
    let mut doc = AnimDoc::new("wave".into(), 11, body().0).unwrap();
    for (f, d) in [(0, 10.0), (10, 50.0)] {
        doc.set_key(1, Kind::Rotation, f, turn(1, d), None).unwrap();
    }
    doc
}

#[test]
fn layers_play_over_the_clip_and_flatten_to_the_same_frames() {
    let (_, rest) = body();
    let mut doc = moving();
    let mut add = Layer::of(&wave(), How::Add, false);
    add.at = 5;
    add.weight = Keyed::Curve(
        Curve::new(vec![
            key_curves::Key::eased(5.0, 0.0, Ease::EaseInOut),
            key_curves::Key::new(15.0, 1.0),
        ])
        .unwrap(),
    );
    let mut over = Layer::of(&wave(), How::Replace, false);
    over.weight = Keyed::Fixed(0.5);
    over.tracks = [(
        (4, Kind::Rotation),
        over.tracks[&(1, Kind::Rotation)].clone(),
    )]
    .into();
    let steps = doc.step_serial();
    assert!(
        doc.edit_layers("Lay", Some(&rest), |l| {
            l.extend([add, over]);
            Ok(())
        })
        .unwrap()
    );
    assert_ne!(doc.step_serial(), steps);
    // Before it starts an added clip holds its first frame, no change.
    let own = |doc: &AnimDoc, f| doc.value_at(1, Kind::Rotation, f).unwrap();
    assert!(near(
        Kind::Rotation,
        doc.sample(3.0).nodes[1].rotation,
        own(&doc, 3.0)
    ));
    // At its end it is all there: 40 degrees more about the same axis.
    let want = turn::hamilton(own(&doc, 15.0), turn(1, 40.0));
    assert!(near(
        Kind::Rotation,
        doc.sample(15.0).nodes[1].rotation,
        want
    ));
    // Half of the way from the model's rest, which was not keyed.
    let half = tags::anim_keys::lerp(Kind::Rotation, rest[4].rotation, turn(1, 50.0), 0.5);
    assert!(near(
        Kind::Rotation,
        doc.sample(20.0).nodes[4].rotation,
        half
    ));

    let played = doc.bake();
    let bytes = encode(&doc, ClipKind::Base).unwrap().bytes;
    assert!(doc.flatten());
    assert!(doc.layers().is_empty());
    for (f, pose) in played.iter().enumerate() {
        let now = doc.sample(f as f32);
        for node in [1, 4] {
            assert!(
                near(
                    Kind::Rotation,
                    now.nodes[node].rotation,
                    pose.nodes[node].rotation
                ),
                "bone {node} at {f}"
            );
        }
    }
    assert_eq!(
        encode(&doc, ClipKind::Base).unwrap().bytes,
        bytes,
        "a build plays the layers"
    );
    assert!(doc.undo());
    assert_eq!(doc.layers().len(), 2);
}

#[test]
fn a_time_edit_takes_the_layers_with_it() {
    let (_, rest) = body();
    let mut doc = moving();
    let mut add = Layer::of(&wave(), How::Add, false);
    add.at = 5;
    doc.edit_layers("Lay", Some(&rest), |l| {
        l.push(add);
        Ok(())
    })
    .unwrap();
    let old = doc.duplicate("old".into()).unwrap();
    let done = edit(&mut doc, "[{do: cut, from: 8, to: 11}]").unwrap();
    for (f, t) in done.source.iter().enumerate() {
        let (a, b) = (doc.sample(f as f32), old.sample(*t as f32));
        assert!(
            distance(Kind::Rotation, a.nodes[1].rotation, b.nodes[1].rotation) < 1e-3,
            "{f}"
        );
    }
    assert!(
        edit(&mut doc, "[{do: loop, over: 4}]")
            .unwrap_err()
            .contains("flatten")
    );
}

#[test]
fn a_source_keeps_its_layers() {
    let mut doc = moving();
    let mut layer = Layer::of(&wave(), How::Add, false);
    layer.nodes = Some(vec![1]);
    doc.edit_layers("Lay", Some(&body().1), |l| {
        l.push(layer);
        Ok(())
    })
    .unwrap();
    let operation = Operation::Replace {
        animation: "walk".into(),
    };
    let source = Source::from_doc("a\\graph".into(), operation.clone(), &doc);
    let read = Source::parse(source.to_yaml().unwrap().as_bytes()).unwrap();
    assert_eq!(read, source);
    assert_eq!(read.doc().unwrap().layers(), doc.layers());
    // A clip with none says nothing of them.
    let plain = Source::from_doc("a\\graph".into(), operation, &moving())
        .to_yaml()
        .unwrap();
    assert!(!plain.contains("layers"), "{plain}");
    // A weight past 1 is refused.
    let mut bad = source;
    bad.layers[0].weight = Keyed::Fixed(2.0);
    assert!(bad.doc().unwrap_err().contains("weight"));
}
