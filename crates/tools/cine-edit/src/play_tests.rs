use key_curves::mouth::Shape;
use key_curves::{Ease, Keyed};
use path_array::ControlPoint;

use crate::doc::{Cinematic, Key, Shot};
use crate::play::{Audible, Frame, Player};
use crate::timeline::*;
use crate::timeline_tests::{add, blank, every_kind, mouth, point_shot, ramp, travel};

fn near(what: &str, got: f64, want: f64, limit: f64) {
    let off = (got - want).abs();
    assert!(
        off <= limit,
        "{what}: got {got}, want {want}, off by {off}, limit {limit}"
    );
}

fn player(build: impl FnOnce(&mut Timeline)) -> Player {
    let mut doc = blank();
    build(doc.timeline.as_mut().unwrap());
    doc.check().unwrap();
    Player::new(&doc).unwrap()
}

#[test]
fn scrubbing_back_shows_what_playing_showed() {
    let p = Player::new(&every_kind()).unwrap();
    let times: Vec<f64> = (0..300).map(|i| f64::from(i) * 0.43 - 2.0).collect();
    let forward: Vec<Frame> = times.iter().map(|t| p.at(*t)).collect();
    for (t, want) in times.iter().zip(&forward).rev() {
        assert_eq!(&p.at(*t), want, "at {t}");
    }
    let again = Player::new(&every_kind()).unwrap();
    assert_eq!(again.at(17.2), p.at(17.2), "another player agrees");
}

#[test]
fn a_line_is_heard_with_its_trim_its_speed_and_its_fades() {
    let p = player(|line| {
        let said = What::Dialogue(Line {
            sound: r"sound\hello".into(),
            speaker: None,
            subtitle: String::new(),
        });
        let clip = add(line, MAIN, 10, 20, said);
        (clip.from, clip.speed) = (6.0, 2.0);
        clip.fade_in = Fade {
            ticks: 10,
            ease: Ease::Linear,
        };
        let tag = |looped| SoundSource::Tag {
            sound: r"sound\wind".into(),
            looped,
        };
        let mut wind = Sound::new(tag(false));
        wind.volume_db = ramp(0.0, -20.0, 10.0);
        add(line, MAIN, 40, 10, What::Sound(wind));
        add(line, MAIN, 0, 60, What::Sound(Sound::new(tag(true))));
        add(line, MAIN, 0, 60, What::Sound(Sound::new(tag(false)))).mute = true;
    });
    let heard = p.audible();
    assert_eq!(
        heard.len(),
        2,
        "not what goes round, nor what is off: {heard:?}"
    );
    let line = &heard[0];
    assert_eq!((line.from, line.to), (10.0, 30.0));
    assert_eq!((line.begins, line.speed), (6.0, 2.0));
    let gain = |a: &Audible, t: f64, want: f64| {
        near("how loud", f64::from(a.gain_at(t)), want, 1e-6);
    };
    gain(line, 10.0, 0.0);
    gain(line, 12.5, 0.25);
    gain(line, 25.0, 1.0);
    gain(&heard[1], 40.0, 1.0);
    gain(&heard[1], 50.0, 0.1);
}

#[test]
fn the_shots_of_an_older_document_play_the_same() {
    let mut doc: Cinematic = blank();
    doc.timeline = None;
    let key = |x: f32| Key {
        position: [x, 0.0, 0.0],
        orientation: [0.0; 3],
    };
    doc.shots = vec![
        Shot::Cut {
            point: "wide".into(),
            ticks: 60,
            travel: 0,
        },
        Shot::Cut {
            point: "close".into(),
            ticks: 30,
            travel: 20,
        },
        Shot::Animation {
            source: "dolly.jma".into(),
            anchor: Some("mark".into()),
            keys: (0..10).map(|k| key(k as f32)).collect(),
        },
    ];
    let p = Player::new(&doc).unwrap();
    let x = |t: f64| p.at(t).camera.unwrap().position[0];
    near("the first point", x(59.9), 0.0, 0.0);
    // Half way through the move, the ease is half way too.
    near("half way over", x(70.0), 2.0, 1e-12);
    near("a quarter of the way", x(65.0), 4.0 * 0.15625, 1e-12);
    near("there", x(80.0), 4.0, 0.0);
    let k = &doc.key_placed(&key(3.0), Some("mark"));
    let v = p.at(93.0).camera.unwrap();
    for i in 0..3 {
        near(
            "a recorded key",
            v.position[i],
            f64::from(k.position[i]),
            1e-5,
        );
        near(
            "a recorded turn",
            v.turn[i],
            f64::from(k.orientation[i]),
            1e-6,
        );
    }
    // Recorded keys are joined up between ticks.
    near(
        "between two keys",
        x(93.5),
        (x(93.0) + x(94.0)) / 2.0,
        1e-12,
    );
    assert_eq!(
        p.at(500.0).camera,
        p.at(100.0).camera,
        "it stays at the end"
    );
}

#[test]
fn a_cut_away_from_a_moving_camera_starts_where_it_had_got_to() {
    let p = player(|l| {
        add(l, MAIN, 0, 30, point_shot("wide"));
        let (second, third) = (l.new_id(), l.new_id());
        let mut move_in = Clip::new(second, "in", 30, 10, point_shot("close"));
        move_in.fade_in = Fade {
            ticks: 20,
            ease: Ease::Linear,
        };
        let mut back = Clip::new(third, "back", 40, 40, point_shot("wide"));
        back.fade_in = Fade {
            ticks: 20,
            ease: Ease::Linear,
        };
        l.main.tracks[0].clips.extend([move_in, back]);
    });
    let x = |t: f64| p.at(t).camera.unwrap().position[0];
    near("half way in when it is cut", x(40.0), 2.0, 1e-12);
    near("half way back", x(50.0), 1.0, 1e-12);
    near("back", x(60.0), 0.0, 1e-12);
}

#[test]
fn the_upper_camera_shows_and_the_lower_one_comes_back() {
    let p = player(|l| {
        add(l, MAIN, 10, 10, point_shot("close"));
        add(l, MAIN, 0, 40, point_shot("wide"));
    });
    let x = |t: f64| p.at(t).camera.map(|c| c.position[0]);
    assert_eq!(
        [x(-1.0), x(5.0), x(10.0), x(20.0)],
        [None, Some(0.0), Some(4.0), Some(0.0)]
    );
    // The same on one track: a short shot over a long one.
    let p = player(|l| {
        add(l, MAIN, 0, 40, point_shot("wide"));
        let id = l.new_id();
        l.main.tracks[0]
            .clips
            .push(Clip::new(id, "over", 10, 10, point_shot("close")));
    });
    let x = |t: f64| p.at(t).camera.unwrap().position[0];
    assert_eq!([x(5.0), x(15.0), x(20.0)], [0.0, 4.0, 0.0]);
}

#[test]
fn speed_along_a_path_does_not_come_from_its_shape() {
    // Handles that make the curve's own parameter run twice as fast in
    // the middle as at the ends.
    let mut path = travel([0.0; 3], [1.0, 0.0, 0.0], 100.0);
    path.path = vec![
        ControlPoint::smooth([0.0; 3], [4.0, 0.0, 0.0]),
        ControlPoint::smooth([10.0, 6.0, 0.0], [0.0, 2.0, 0.0]),
        ControlPoint::smooth([0.0, 9.0, 0.0], [-2.0, 0.0, 0.0]),
    ];
    let length = path_array::Curve::new(&path.path, false).unwrap().length();
    let p = player(|l| {
        add(
            l,
            MAIN,
            0,
            100,
            What::Camera(Camera::new(Stand::Path(path))),
        );
    });
    let place = |t: f64| p.at(t).camera.unwrap().position;
    // The path keeps its length at 128 places a stretch, and the speed
    // between two of them is a few hundredths out.
    for i in 0..1000 {
        let (a, b) = (place(f64::from(i) / 10.0), place(f64::from(i + 1) / 10.0));
        let step = (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f64>().sqrt();
        near(
            &format!("step {i}"),
            step,
            length / 1000.0,
            length / 1000.0 * 0.05,
        );
    }
}

#[test]
fn a_camera_follows_who_it_looks_at() {
    let p = player(|l| {
        let mut shot = Camera::new(Stand::Point {
            point: "wide".into(),
        });
        shot.look = Some(Look::Actor {
            actor: "chief".into(),
            lift: 2.0,
        });
        shot.roll = Some(Keyed::Fixed(0.1));
        add(l, MAIN, 0, 60, What::Camera(shot));
        let walk = Move {
            travel: travel([5.0, 0.0, 0.0], [5.0, 5.0, 0.0], 30.0),
            yaw: None,
        };
        add(l, MAIN, 10, 30, What::Move(walk));
    });
    // The point is at height 2 over nought, level with 2 above the actor.
    let turn = |t: f64| p.at(t).camera.unwrap().turn;
    near(
        "at the cast's own place",
        turn(0.0)[0],
        2.0_f64.atan2(1.0),
        1e-12,
    );
    near("as the walk starts", turn(10.0)[0], 0.0, 1e-12);
    near(
        "as it ends",
        turn(40.0)[0],
        std::f64::consts::FRAC_PI_4,
        1e-9,
    );
    near("level", turn(40.0)[1], 0.0, 1e-9);
    near("rolled", turn(40.0)[2], 0.1, 1e-12);
    let chief = &p.at(200.0).actors[0];
    near("he stays where he walked to", chief.position[1], 5.0, 1e-9);
    near(
        "facing the way he went",
        chief.yaw,
        std::f64::consts::FRAC_PI_2,
        1e-9,
    );
}

#[test]
fn a_camera_goes_along_with_somebody() {
    let p = player(|l| {
        let shot = Camera::new(Stand::With {
            actor: "chief".into(),
            offset: [-2.0, 0.0, 1.0],
            turn: [0.5, -0.1, 0.0],
        });
        add(l, MAIN, 0, 60, What::Camera(shot));
        let walk = Move {
            travel: travel([5.0, 0.0, 0.0], [5.0, 5.0, 0.0], 30.0),
            yaw: None,
        };
        add(l, MAIN, 10, 30, What::Move(walk));
    });
    for (t, y) in [(10.0, 0.0), (25.0, 2.5), (50.0, 5.0)] {
        let v = p.at(t).camera.unwrap();
        for (got, want) in v.position.into_iter().zip([3.0, y, 1.0]) {
            near(&format!("beside them at {t}"), got, want, 1e-9);
        }
        assert_eq!(v.turn, [0.5, -0.1, 0.0], "it keeps its own turn");
    }
}

#[test]
fn a_shake_stays_within_its_limits_and_has_no_jumps() {
    let shaken = |seed, shift| {
        player(|l| {
            let mut shot = Camera::new(Stand::Point {
                point: "wide".into(),
            });
            shot.shake = Some(Shake {
                shift: Keyed::Fixed(shift),
                turn: Keyed::Fixed(0.0),
                rate: 5.0,
                seed,
            });
            add(l, MAIN, 0, 300, What::Camera(shot));
        })
    };
    let (p, other, still) = (shaken(1, 0.5), shaken(2, 0.5), shaken(1, 0.0));
    let x = |p: &Player, t: f64| p.at(t).camera.unwrap().position[0];
    let (mut most, mut jump, mut apart) = (0.0_f64, 0.0_f64, 0.0_f64);
    for i in 0..2999 {
        let t = f64::from(i) / 10.0;
        most = most.max(x(&p, t).abs());
        jump = jump.max((x(&p, t + 0.1) - x(&p, t)).abs());
        apart = apart.max((x(&p, t) - x(&other, t)).abs());
        near("no shake", x(&still, t), 0.0, 0.0);
    }
    assert!(
        most <= 0.5 && most > 0.2,
        "most {most}, limit 0.5 and more than 0.2"
    );
    // A sixtieth of a step at up to 1.5 times the slope of 2 over a step.
    assert!(jump <= 0.5 * 3.0 / 60.0 + 1e-9, "jump {jump}, limit 0.025");
    assert!(apart > 0.1, "another seed is only {apart} away, wanted 0.1");
}

#[test]
fn clips_fade_in_and_out() {
    let p = player(|l| {
        let clip = add(
            l,
            MAIN,
            10,
            40,
            What::Title(TitleCard {
                title: "one".into(),
                text: "One".into(),
            }),
        );
        clip.fade_in = Fade {
            ticks: 10,
            ease: Ease::Linear,
        };
        clip.fade_out = Fade {
            ticks: 20,
            ease: Ease::EaseIn,
        };
        add(
            l,
            MAIN,
            0,
            60,
            What::Fade(Colour {
                colour: [1.0, 0.0, 0.0],
                amount: ramp(0.0, 1.0, 60.0),
            }),
        );
    });
    let opacity = |t: f64| p.at(t).titles.first().map(|s| s.opacity);
    assert_eq!([opacity(9.9), opacity(50.0)], [None, None]);
    for (t, want) in [(10.0, 0.0), (15.0, 0.5), (25.0, 1.0), (40.0, 0.25)] {
        near(&format!("at {t}"), opacity(t).unwrap(), want, 1e-12);
    }
    near("the red", p.at(30.0).fades[0].amount, 0.5, 1e-12);
}

#[test]
fn calls_run_once_as_play_passes_them() {
    let p = player(|l| {
        l.sequences.insert("inner".into(), Sequence::default());
        let call = |c: &str| What::Event(Event { call: c.into() });
        add(l, MAIN, 0, 1, call("(first)"));
        add(l, MAIN, 20, 1, call("(second)"));
        add(l, "inner", 0, 9, call("(passed already)"));
        add(l, "inner", 10, 1, call("(inside)"));
        // Starts part way into the first call's clip.
        add(
            l,
            MAIN,
            30,
            20,
            What::Sequence(Nested {
                sequence: "inner".into(),
            }),
        )
        .from = 5.0;
    });
    let calls = |from, to| {
        p.events(from, to)
            .map(|(t, c)| (t, c.to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(calls(-1.0, 19.0), [(0.0, "(first)".to_owned())]);
    assert_eq!(calls(19.0, 20.0), [(20.0, "(second)".to_owned())]);
    assert!(calls(20.0, 20.0).is_empty());
    assert_eq!(calls(20.0, 90.0), [(35.0, "(inside)".to_owned())]);
}

#[test]
fn what_an_actor_does() {
    let p = Player::new(&every_kind()).unwrap();
    let chief = &p.at(5.0).actors[0];
    assert_eq!(chief.body.len(), 1);
    let mouth = chief.mouth.unwrap();
    near("the mouth", mouth.get(Shape::Open), 0.5, 1e-12);
    near("nothing else", mouth.sum(), 0.5, 1e-12);
    assert_eq!(chief.expression.as_deref(), Some("angry"));
    assert_eq!(chief.weapon, Some(Some(r"objects\weapons\smg".to_owned())));
    let after = &p.at(45.0).actors[0];
    assert_eq!((after.weapon.clone(), after.mouth), (None, None));
    // An effect on him goes where he goes.
    let effect = &p.at(5.0).effects[0];
    assert_eq!(effect.place.position, chief.position);
    assert_eq!(
        effect.place.on,
        Some(("chief".to_owned(), "head".to_owned()))
    );
}

#[test]
fn the_later_mouth_has_the_say_and_fades() {
    let p = player(|l| {
        let face = |shape| {
            What::Face(Face {
                mouth: Some(mouth(shape, Keyed::Fixed(0.8))),
                expression: None,
            })
        };
        add(l, MAIN, 0, 30, face(Shape::Open));
        add(l, MAIN, 10, 10, face(Shape::Round)).fade_in = Fade {
            ticks: 4,
            ease: Ease::Linear,
        };
        // An expression alone leaves the mouth as it is.
        let only = What::Face(Face {
            mouth: None,
            expression: Some("angry".into()),
        });
        add(l, MAIN, 25, 5, only);
    });
    for (t, shape, want) in [
        (5.0, Shape::Open, 0.8),
        (12.0, Shape::Round, 0.4),
        (15.0, Shape::Round, 0.8),
        (26.0, Shape::Open, 0.8),
    ] {
        let mouth = p.mouth_of("chief", t).unwrap();
        near(shape.name(), mouth.get(shape), want, 1e-12);
        near("the sum", mouth.sum(), want, 1e-12);
    }
    assert_eq!(p.mouth_of("chief", 30.0), None);
    assert_eq!(p.mouth_of("sarge", 5.0), None);
}

#[test]
fn the_hour_stays_and_muted_things_do_not_play() {
    let mut doc = every_kind();
    let p = Player::new(&doc).unwrap();
    near("half way", p.at(15.0).hour.unwrap(), 6.5, 1e-12);
    near("long after", p.at(400.0).hour.unwrap(), 7.0, 1e-12);
    for t in &mut doc.timeline.as_mut().unwrap().main.tracks {
        t.mute = true;
    }
    let p = Player::new(&doc).unwrap();
    let f = p.at(15.0);
    assert_eq!((f.camera, f.hour, f.titles.len()), (None, None, 0));
}
