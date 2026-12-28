use key_curves::mouth::{MouthKeys, Shape};
use key_curves::{Curve, Ease, Keyed};
use path_array::ControlPoint;

use crate::doc::{Cinematic, Flag, Point};
use crate::play::flatten;
use crate::timeline::*;

/// A straight line of a path, evenly run along from tick 0 to `ticks`.
pub fn travel(from: Vec3, to: Vec3, ticks: f64) -> Travel {
    let third: Vec3 = std::array::from_fn(|i| (to[i] - from[i]) / 3.0);
    Travel {
        path: vec![
            ControlPoint::smooth(from, third),
            ControlPoint::smooth(to, third),
        ],
        along: ramp(0.0, 1.0, ticks),
    }
}

/// From one value at tick 0 to another at `ticks`.
pub fn ramp(from: f64, to: f64, ticks: f64) -> Keyed<f64> {
    let mut curve = Curve::one(0.0, from).unwrap();
    curve.set(ticks, to).unwrap();
    Keyed::Curve(curve)
}

/// A mouth that makes one shape.
pub fn mouth(shape: Shape, weight: Keyed<f64>) -> MouthKeys {
    let mut keys = MouthKeys::default();
    keys.set(shape, weight).unwrap();
    keys
}

/// Adds a track with one clip, and gives back the clip.
pub fn add<'a>(
    line: &'a mut Timeline,
    sequence: &str,
    at: u32,
    len: u32,
    what: What,
) -> &'a mut Clip {
    let kind = what.kind();
    let (track, clip) = (line.new_id(), line.new_id());
    let mut row = Track::new(track, kind.name(), kind);
    if kind.acts() {
        row.actor = Some("chief".into());
    }
    row.clips.push(Clip::new(clip, kind.name(), at, len, what));
    let tracks = &mut line.sequence_mut(sequence).unwrap().tracks;
    tracks.push(row);
    &mut tracks.last_mut().unwrap().clips[0]
}

pub fn point_shot(point: &str) -> What {
    What::Camera(Camera::new(Stand::Point {
        point: point.into(),
    }))
}

/// A document with an empty timeline, two camera points, a flag and an
/// actor.
pub fn blank() -> Cinematic {
    let mut doc = Cinematic::new("Test", "example");
    doc.points = vec![
        Point {
            name: "wide".into(),
            position: [0.0, 0.0, 2.0],
            orientation: [0.0; 3],
        },
        Point {
            name: "close".into(),
            position: [4.0, 0.0, 1.0],
            orientation: [3.0, 0.0, 0.0],
        },
    ];
    doc.flags = vec![Flag {
        name: "mark".into(),
        position: [10.0, 0.0, 0.0],
        facing: [0.5, 0.0],
    }];
    let mut line = Timeline::new();
    line.cast.push(Actor {
        name: "chief".into(),
        object: "chief_object".into(),
        tag: None,
        position: [1.0, 2.0, 0.0],
        yaw: 0.25,
    });
    doc.with_timeline(line)
}

/// One clip of every kind, and one of every way to say where something is.
pub fn every_kind() -> Cinematic {
    let mut doc = blank();
    let mut line = doc.timeline.take().unwrap();
    line.sequences.insert("inner".into(), Sequence::default());
    add(&mut line, "inner", 0, 30, point_shot("close"));
    let mut shot = Camera::new(Stand::Path(travel([0.0; 3], [9.0, 0.0, 0.0], 60.0)));
    shot.look = Some(Look::Actor {
        actor: "chief".into(),
        lift: 0.6,
    });
    shot.roll = Some(Keyed::Fixed(0.1));
    shot.fov = Some(ramp(70.0, 35.0, 60.0));
    shot.focus = Some(Focus {
        distance: Keyed::Fixed(5.0),
        blur: Keyed::Fixed(0.5),
    });
    shot.shake = Some(Shake {
        shift: Keyed::Fixed(0.02),
        turn: Keyed::Fixed(0.01),
        rate: 4.0,
        seed: 7,
    });
    let place = || Spot::Place {
        position: Keyed::Fixed([1.0, 2.0, 3.0]),
        turn: Keyed::Fixed([0.0; 3]),
    };
    let on_chief = || Spot::Actor {
        actor: "chief".into(),
        marker: "head".into(),
    };
    let mut keyed = Camera::new(Stand::Keys {
        position: Keyed::Fixed([0.0; 3]),
        turn: Keyed::Fixed([0.0; 3]),
    });
    keyed.look = Some(Look::Place {
        position: Keyed::Fixed([5.0, 5.0, 0.0]),
    });
    for (at, what) in [
        (0, What::Camera(shot)),
        (60, What::Camera(keyed)),
        (
            0,
            What::Body(Body::Animation {
                graph: r"objects\chief".into(),
                animation: "walk".into(),
                looped: true,
                anchor: None,
            }),
        ),
        (
            30,
            What::Body(Body::Recording {
                recording: "chief_walk".into(),
            }),
        ),
        (
            0,
            What::Move(Move {
                travel: travel([1.0, 2.0, 0.0], [5.0, 2.0, 0.0], 60.0),
                yaw: None,
            }),
        ),
        (
            0,
            What::Face(Face {
                mouth: Some(mouth(Shape::Open, ramp(0.0, 1.0, 10.0))),
                expression: Some("angry".into()),
            }),
        ),
        (
            0,
            What::Weapon(Weapon {
                weapon: Some(r"objects\weapons\smg".into()),
            }),
        ),
        (
            5,
            What::Dialogue(Line {
                sound: r"sound\line".into(),
                speaker: None,
                subtitle: "Hello.".into(),
            }),
        ),
        (
            0,
            What::Sound(Sound {
                source: SoundSource::Mix {
                    mix: "score".into(),
                },
                volume_db: Keyed::Fixed(-6.0),
            }),
        ),
        (
            0,
            What::Sound(Sound {
                source: SoundSource::Tag {
                    sound: r"sound\wind".into(),
                    looped: true,
                },
                volume_db: Keyed::Fixed(0.0),
            }),
        ),
        (
            0,
            What::Light(Light {
                spot: place(),
                colour: Keyed::Fixed([1.0; 3]),
                brightness: ramp(0.0, 2.0, 30.0),
                reach: Keyed::Fixed(4.0),
            }),
        ),
        (
            0,
            What::Effect(Effect {
                effect: r"effects\spark".into(),
                spot: on_chief(),
            }),
        ),
        (
            0,
            What::Effect(Effect {
                effect: r"effects\dust".into(),
                spot: Spot::Flag {
                    flag: "mark".into(),
                },
            }),
        ),
        (
            0,
            What::Title(TitleCard {
                title: "chapter".into(),
                text: "One".into(),
            }),
        ),
        (
            0,
            What::Fade(Colour {
                colour: [0.0; 3],
                amount: Keyed::Fixed(1.0),
            }),
        ),
        (
            0,
            What::TimeOfDay(TimeOfDay {
                hour: ramp(6.0, 8.0, 60.0),
            }),
        ),
        (
            10,
            What::Event(Event {
                call: "(print hello)".into(),
            }),
        ),
        (
            90,
            What::Sequence(Nested {
                sequence: "inner".into(),
            }),
        ),
    ] {
        add(&mut line, MAIN, at, 30, what);
    }
    line.main.marks.push(Mark {
        id: line.next_id,
        from: 5,
        to: 5,
        text: "beat".into(),
    });
    line.next_id += 1;
    line.main.work = Some(Range { from: 0, to: 60 });
    doc.timeline = Some(line);
    doc
}

#[test]
fn every_kind_of_clip_reads_back() {
    let doc = every_kind();
    doc.check().unwrap();
    let kinds: std::collections::BTreeSet<Kind> = doc
        .timeline
        .as_ref()
        .unwrap()
        .main
        .tracks
        .iter()
        .map(|t| t.kind)
        .collect();
    assert_eq!(
        kinds.len(),
        Kind::ALL.len() - 1,
        "every kind but the folder: {kinds:?}"
    );
    let text = doc.to_yaml();
    let back = Cinematic::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(back, doc);
    assert_eq!(back.to_yaml(), text);
}

#[test]
fn a_mouth_has_a_value_for_each_shape_it_makes() {
    let mut keys = mouth(Shape::Open, ramp(0.0, 1.0, 10.0));
    keys.set(Shape::Wide, Keyed::Fixed(0.5)).unwrap();
    let mut what = What::Face(Face {
        mouth: Some(keys),
        expression: None,
    });
    let names = |what: &What| -> Vec<_> { what.props().iter().map(|(n, _)| *n).collect() };
    assert_eq!(names(&what), ["mouth_open", "mouth_wide"]);
    for (name, prop) in what.props_mut() {
        if let (PropMut::Number(v), "mouth_wide") = (prop, name) {
            *v = Keyed::Fixed(1.5);
        }
    }
    // A change through a value is looked at with the rest of the document.
    let mut doc = blank();
    add(doc.timeline.as_mut().unwrap(), MAIN, 0, 10, what);
    let why = doc.check().unwrap_err().to_string();
    assert!(
        why.contains("the mouth's wide is 1.5: a weight is 0 to 1"),
        "{why}"
    );
}

#[test]
fn a_document_without_a_timeline_is_written_as_it_always_was() {
    let text = "format: 1
title: The arrival
script: the_arrival
map: example
points:
- name: a
  position:
  - 0.0
  - 0.0
  - 2.0
  orientation:
  - 0.0
  - 0.0
  - 0.0
titles:
- name: title_0
  text: Chapter one
  tick: 30
  seconds:
  - 0.5
  - 2.0
  - 0.5
shots:
- kind: cut
  point: a
  ticks: 75
";
    assert_eq!(Cinematic::parse(text).unwrap().to_yaml(), text);
}

#[test]
fn values_have_the_same_names_to_read_and_to_change() {
    let mut line = every_kind().timeline.unwrap();
    for t in &mut line.main.tracks {
        for c in &mut t.clips {
            let read: Vec<_> = c.what.props().iter().map(|p| p.0).collect();
            let write: Vec<_> = c.what.props_mut().iter().map(|p| p.0).collect();
            assert_eq!(read, write, "{}", c.name);
        }
    }
    let shot = line.main.tracks[0].clips[0].what.props();
    let names: Vec<_> = shot.iter().map(|p| p.0).collect();
    assert_eq!(
        names,
        [
            "along",
            "roll",
            "fov",
            "focus_distance",
            "focus_blur",
            "shake_shift",
            "shake_turn"
        ]
    );
    assert_eq!(shot[2].1.times(), [0.0, 60.0]);
    assert_eq!(shot[1].1.times(), [0.0; 0]);
}

#[test]
fn a_timeline_that_cannot_play_says_why() {
    type Break = fn(&mut Timeline);
    let cases: [(&str, Break); 18] = [
        ("lasts no time", |l| l.main.tracks[0].clips[0].len = 0),
        ("speed 0", |l| l.main.tracks[0].clips[0].speed = 0.0),
        ("two things have the id", |l| {
            l.main.tracks[1].id = l.main.tracks[0].id
        }),
        ("is not past", |l| l.next_id = 3),
        ("nobody in the cast is \"chief\"", |l| l.cast.clear()),
        ("nobody is named to do this", |l| {
            l.main.tracks[2].actor = None
        }),
        ("in the cast twice", |l| l.cast.push(l.cast[0].clone())),
        ("no camera point \"away\"", |l| {
            l.main.tracks[0].clips[0].what = point_shot("away")
        }),
        ("can't go on a Camera track", |l| {
            l.main.tracks[0].clips[0].what = What::Event(Event { call: "(x)".into() });
        }),
        ("no folder 9999", |l| l.main.tracks[0].within = Some(9999)),
        ("a folder holds no clips", |l| {
            l.main.tracks[0].kind = Kind::Folder
        }),
        ("out of order", |l| {
            let mut late = l.main.tracks[0].clips[0].clone();
            late.id = l.new_id();
            late.at = 100;
            l.main.tracks[0].clips.insert(0, late);
        }),
        ("no fade out", |l| {
            l.main.tracks[0].clips[0].fade_out.ticks = 5
        }),
        ("its path", |l| {
            if let What::Camera(Camera {
                stand: Stand::Path(t),
                ..
            }) = &mut l.main.tracks[0].clips[0].what
            {
                t.path.truncate(1);
            }
        }),
        ("in brackets", |l| {
            let track = l
                .main
                .tracks
                .iter_mut()
                .find(|t| t.kind == Kind::Event)
                .unwrap();
            track.clips[0].what = What::Event(Event {
                call: "print".into(),
            });
        }),
        ("inside itself", |l| {
            add(
                l,
                "inner",
                0,
                10,
                What::Sequence(Nested {
                    sequence: "inner".into(),
                }),
            );
        }),
        ("no sequence \"gone\"", |l| {
            add(
                l,
                "inner",
                0,
                10,
                What::Sequence(Nested {
                    sequence: "gone".into(),
                }),
            );
        }),
        ("the work area", |l| {
            l.main.work = Some(Range { from: 9, to: 9 })
        }),
    ];
    for (want, break_it) in cases {
        let mut doc = every_kind();
        break_it(doc.timeline.as_mut().unwrap());
        let said = doc.check().expect_err(want);
        assert!(said.contains(want), "wanted {want:?}, said {said:?}");
    }
    let mut doc = every_kind();
    doc.shots.push(crate::doc::Shot::Cut {
        point: "wide".into(),
        ticks: 5,
        travel: 0,
    });
    assert!(doc.check().unwrap_err().contains("not both"));
}

#[test]
fn folders_mute_solo_and_lock_what_is_in_them() {
    let mut line = Timeline::new();
    let [chief, body, face, other] = std::array::from_fn(|_| line.new_id());
    let mut folder = Track::new(chief, "Master Chief", Kind::Folder);
    folder.actor = Some("chief".into());
    line.main.tracks = vec![
        folder,
        Track {
            within: Some(chief),
            ..Track::new(body, "Body", Kind::Body)
        },
        Track {
            within: Some(chief),
            ..Track::new(face, "Face", Kind::Face)
        },
        Track::new(other, "Music", Kind::Sound),
    ];
    let s = &mut line.main;
    assert_eq!((s.actor_of(body), s.actor_of(other)), (Some("chief"), None));
    let plays = |s: &Sequence| [body, face, other].map(|id| s.plays(id));
    s.track_mut(chief).unwrap().mute = true;
    assert_eq!(plays(s), [false, false, true]);
    s.track_mut(chief).unwrap().mute = false;
    s.track_mut(face).unwrap().solo = true;
    assert_eq!(plays(s), [false, true, false]);
    s.track_mut(chief).unwrap().solo = true;
    assert_eq!(plays(s), [true, true, false]);
    s.track_mut(chief).unwrap().lock = true;
    assert_eq!((s.is_locked(body), s.is_locked(other)), (true, false));
}

#[test]
fn a_take_swaps_with_the_one_in_use() {
    let mut clip = Clip::new(1, "take 1", 0, 30, point_shot("wide"));
    clip.from = 4.0;
    clip.add_take("take 2", point_shot("close"));
    assert_eq!((clip.name.as_str(), clip.from), ("take 2", 0.0));
    clip.choose_take(0).unwrap();
    assert_eq!((clip.name.as_str(), clip.from), ("take 1", 4.0));
    assert_eq!(clip.what, point_shot("wide"));
    assert_eq!(clip.takes[0].what, point_shot("close"));
    assert!(clip.choose_take(1).is_err());
}

#[test]
fn a_nested_clip_is_laid_out_on_the_main_time() {
    let mut line = Timeline::new();
    line.sequences.insert("inner".into(), Sequence::default());
    add(&mut line, "inner", 0, 20, point_shot("wide"));
    add(&mut line, "inner", 20, 20, point_shot("close"));
    // Half speed, from tick 10 of it, for 40 ticks: ticks 10 to 30.
    let nested = add(
        &mut line,
        MAIN,
        100,
        40,
        What::Sequence(Nested {
            sequence: "inner".into(),
        }),
    );
    (nested.from, nested.speed) = (10.0, 0.5);
    let flat = flatten(&line).unwrap();
    let spans: Vec<_> = flat
        .iter()
        .map(|f| (f.start, f.end, f.content(120.0)))
        .collect();
    assert_eq!(spans, [(100.0, 120.0, 20.0), (120.0, 140.0, 0.0)]);
}

#[test]
fn many_nested_sequences_are_refused_not_laid_out_for_ever() {
    let mut line = Timeline::new();
    let names: Vec<String> = (0..7).map(|i| format!("s{i}")).collect();
    for name in &names {
        line.sequences.insert(name.clone(), Sequence::default());
    }
    for (i, name) in names.iter().enumerate() {
        let from = if i == 0 { MAIN } else { &names[i - 1] };
        for _ in 0..20 {
            add(
                &mut line,
                from,
                0,
                10,
                What::Sequence(Nested {
                    sequence: name.clone(),
                }),
            );
        }
    }
    assert!(flatten(&line).unwrap_err().contains("more than"));
}

#[test]
fn shots_and_titles_become_clips() {
    let mut doc = blank();
    doc.timeline = None;
    doc.shots = vec![
        crate::doc::Shot::Cut {
            point: "wide".into(),
            ticks: 60,
            travel: 0,
        },
        crate::doc::Shot::Cut {
            point: "close".into(),
            ticks: 30,
            travel: 15,
        },
    ];
    doc.titles = vec![crate::doc::Title {
        name: "chapter".into(),
        text: "One".into(),
        tick: 70,
        seconds: [0.5, 2.0, 0.5],
    }];
    let line = doc.to_timeline();
    let after = doc.with_timeline(line.clone());
    after.check().unwrap();
    assert_eq!(after.ticks(), doc.ticks());
    let clips: Vec<_> = line
        .main
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(|c| (c.at, c.len))
        .collect();
    assert_eq!(clips, [(0, 60), (60, 30), (70, 90)]);
    assert_eq!(
        line.main.tracks[0].clips[1].fade_in,
        Fade {
            ticks: 15,
            ease: Ease::EaseInOut
        }
    );
    assert_eq!(after.to_timeline(), line, "a second time changes nothing");
}
