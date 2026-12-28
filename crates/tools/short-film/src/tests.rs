use crate::*;

fn span(from: f64, to: f64) -> Span {
    Span { from, to }
}
fn animation(name: &str) -> Animation {
    Animation::Clip {
        graph: "invented graph".into(),
        name: name.into(),
        looped: true,
    }
}
fn person(id: Id, height: f64) -> Person {
    let mut person = Person::new(
        id,
        format!("Person {id}"),
        format!("invented model {id}"),
        height,
    );
    person.idle = Some(animation("idle"));
    person.walk = Some(animation("walk"));
    person.dance = Some(animation("dance"));
    person
}
fn game_sound(name: &str) -> AudioSource {
    AudioSource::Game {
        sound: name.to_owned(),
        range: 0,
        permutation: 0,
    }
}
fn talking() -> Film {
    starting_film(
        Starter::TwoPeopleTalking,
        "Made up",
        10.0,
        Backdrop::NeonGrid,
        vec![person(1, 0.9), person(2, 0.6)],
    )
    .unwrap()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8, "{a} != {b}");
}

#[test]
fn film_text_round_trips_and_rejects_an_unknown_version() {
    let mut film = talking();
    let id = film.next_id();
    film.recordings.push(Recording {
        id,
        name: "Invented".into(),
        sample_rate: 48000,
        channels: 1,
        samples: vec![0, -100, 300].into(),
    });
    let text = film.save().unwrap();
    assert_eq!(Film::open(&text).unwrap(), film);
    let unknown = text.replace("\"version\": 1", "\"version\": 999");
    assert!(Film::open(&unknown).unwrap_err().contains("version 999"));
    assert!(
        Film::open("{\"version\":999,\"film\":null}")
            .unwrap_err()
            .contains("version 999")
    );
}

#[test]
fn history_is_atomic_and_restores_references() {
    let film = talking();
    let mut steps = History::new(film.clone());
    let first = film.people[0].id;
    let malformed = Command::Batch(vec![Command::Remove(first), Command::Range(span(3.0, 1.0))]);
    assert!(steps.apply("Bad edit", malformed).is_err());
    assert_eq!(steps.film(), &film);
    assert_eq!(steps.undo(), None);

    steps
        .apply("Remove person", Command::Remove(first))
        .unwrap();
    assert!(steps.film().lines.iter().all(|line| line.person != first));
    steps.film().check().unwrap();
    assert_eq!(steps.undo(), Some("Remove person"));
    assert_eq!(steps.film(), &film);
    steps
        .apply("Same title", Command::Name(film.name.clone()))
        .unwrap();
    assert_eq!(steps.redo(), Some("Remove person"));
    assert_eq!(steps.undo(), Some("Remove person"));
    steps
        .apply("New look", Command::SetLook(Look::Disco))
        .unwrap();
    assert_eq!(steps.film().look, Some(Look::Disco));
    assert_ne!(steps.film().lights, film.lights);
    assert_eq!(steps.redo(), None);
}

#[test]
fn starting_films_use_the_cast_animations() {
    let actor = person(0, 0.7);
    let new = |starter, people| {
        starting_film(
            starter,
            "Test",
            10.0,
            Backdrop::PlainStage {
                colour: [0.2, 0.3, 0.4],
            },
            people,
        )
        .unwrap()
    };
    let walk = new(Starter::SomeoneWalksIn, vec![actor.clone()]);
    let start = evaluate(&walk, 0.0, Shape::Wide.size());
    let mid = evaluate(&walk, 3.25, Shape::Wide.size());
    let end = evaluate(&walk, 6.5, Shape::Wide.size());
    assert_eq!(start.people[0].animation, actor.walk);
    assert_eq!(end.people[0].animation, actor.idle);
    assert_eq!(end.people[0].animation_time, 0.0);
    assert_ne!(start.camera.position, end.camera.position);
    for i in 0..3 {
        near(
            mid.people[0].place.position[i],
            (start.people[0].place.position[i] + end.people[0].place.position[i]) * 0.5,
        );
    }
    let dance = new(Starter::ADance, vec![actor.clone(), person(1, 0.8)]);
    let frame = evaluate(&dance, 5.0, Shape::Wide.size());
    assert_eq!(frame.people[0].animation, actor.dance);
    assert_eq!(frame.people[0].animation_time, 5.0);
    assert_eq!(frame.people[1].animation, actor.dance);
    let walk_in = new(Starter::SomeoneWalksIn, vec![actor.clone(), person(1, 0.8)]);
    let before = evaluate(&walk_in, 0.0, Shape::Wide.size());
    let after = evaluate(&walk_in, 5.0, Shape::Wide.size());
    assert_eq!(before.people[0].place, after.people[0].place);
    assert_ne!(before.people[1].place, after.people[1].place);
    let nothing = new(Starter::Nothing, vec![]);
    let frame = evaluate(&nothing, 0.0, Shape::Wide.size());
    assert!(frame.people.is_empty() && frame.shot.is_none());
    assert_eq!(frame.lights.len(), 3);
    assert_eq!(talking().lines.len(), 2);
}

#[test]
fn dance_cycles_align_with_selected_local_music() {
    let film = starting_film(
        Starter::ADance,
        "Dance",
        10.0,
        Backdrop::NeonGrid,
        vec![person(0, 0.7), person(0, 0.8)],
    )
    .unwrap();
    let tempo = sound_edit::tempo::Tempo {
        bpm: 120.0,
        beat_ms: 500.0,
        offset_ms: 125.0,
        confidence: 1.0,
    };
    let cycles = [(film.people[0].id, 1.6), (film.people[1].id, 2.4)];
    let dance = dance_to_music(&film, game_sound("invented beat"), tempo, 4, &cycles).unwrap();
    let mut history = History::new(film.clone());
    history.apply("Dance to the music", dance).unwrap();
    let four_beats = evaluate(history.film(), 2.0, Shape::Wide.size());
    near(four_beats.people[0].animation_time, 1.6);
    near(four_beats.people[1].animation_time, 2.4);
    let plan = sound_plan(history.film());
    assert_eq!(plan.cues[0].bus, Bus::Music);
    assert_eq!(plan.cues[0].offset, 0.125);
    assert_eq!(history.undo(), Some("Dance to the music"));
    assert_eq!(history.film(), &film);
}

#[test]
fn frame_uses_moving_targets_words_and_fades() {
    let mut film = talking();
    let speaker = film.people[0].id;
    let partner = film.people[1].id;
    let id = film.next_id();
    film.people[0].nods = true;
    film.props.push(Prop {
        id,
        name: "Prop".into(),
        model: "invented prop".into(),
        map: None,
        variant: None,
        place: Place {
            position: [1.0, 2.0, 3.0],
            facing: std::f64::consts::FRAC_PI_2,
        },
        scale: 2.0,
    });
    film.people[1].actions.push(Action {
        span: span(0.0, 4.0),
        what: ActionKind::Walk {
            mark: [2.475, 0.0, 0.0],
            speed: 0.5,
        },
    });
    film.people[0].actions.extend([
        Action {
            span: span(1.0, 3.0),
            what: ActionKind::Reach {
                hand: Hand::Right,
                target: Target::Prop {
                    id,
                    offset: [1.0, 0.0, 0.0],
                },
            },
        },
        Action {
            span: span(3.0, 4.0),
            what: ActionKind::Hug { person: partner },
        },
        Action {
            span: span(1.0, 2.6),
            what: ActionKind::Face { face: Face::Angry },
        },
    ]);
    film.lines[0].text = "One two".into();
    film.lines[0].words = vec![
        Word {
            text: "One".into(),
            span: span(0.1, 0.6),
        },
        Word {
            text: "two".into(),
            span: span(0.9, 1.4),
        },
    ];
    let mut mouth = MouthKeys::default();
    mouth
        .set(
            cine_edit::key_curves::mouth::Shape::Open,
            cine_edit::Keyed::Fixed(0.4),
        )
        .unwrap();
    film.lines[0].mouth = Some(mouth);
    film.black_bars = true;
    film.fades.push(Fade {
        id: id + 1,
        span: span(0.0, 3.0),
        colour: [0.2; 3],
        from: 1.0,
        to: 0.0,
    });
    film.titles.push(Title {
        id: id + 2,
        span: span(1.0, 2.0),
        text: "Title".into(),
    });
    film.check().unwrap();
    let frame = evaluate(&film, 1.5, Shape::Wide.size());
    let actor = &frame.people[0];
    assert_eq!(actor.id, speaker);
    assert_eq!(actor.face, Face::Angry);
    assert_eq!(actor.hands[0].hand, Hand::Right);
    near(actor.hands[0].position[0], 1.0);
    near(actor.hands[0].position[1], 4.0);
    assert_eq!(actor.look, Some([1.225, 0.0, 0.6]));
    near(actor.mouth.sum(), 0.4);
    assert!(actor.nod > 0.0);
    assert!(frame.black_bars);
    near(frame.fades[0].opacity, 0.5);
    assert_eq!(frame.titles.len(), 1);
    assert_eq!(frame.subtitle.unwrap().word, Some(0));
    assert_eq!(
        evaluate(&film, 1.95, Shape::Wide.size())
            .subtitle
            .unwrap()
            .word,
        None
    );
    assert_eq!(
        evaluate(&film, 3.2, Shape::Wide.size()).people[0]
            .hands
            .len(),
        2
    );
    film.lines[0].subtitle = false;
    film.lines[0].lips = false;
    let toggled = evaluate(&film, 1.5, Shape::Wide.size());
    assert!(toggled.subtitle.is_none());
    assert_eq!(toggled.speech[0].word, Some(0));
    near(toggled.people[0].mouth.sum(), 0.0);
    assert!(toggled.people[0].nod > 0.0);
}

#[test]
fn suggested_shots_fit_people_for_wide_square_and_tall() {
    use crate::math::{cross, dot, sub, unit};

    let mut film = talking();
    let shots = suggested_shots(&film, 2.0);
    assert_eq!(shots.len(), 8);
    let mut previous = None;
    for shape in [Shape::Wide, Shape::Square, Shape::Tall] {
        let size = shape.size();
        film.shots = vec![shots[0].clone()];
        let frame = evaluate(&film, 2.0, size);
        let camera = frame.camera;
        let forward = unit(sub(camera.target, camera.position), [1.0, 0.0, 0.0]);
        let right = unit(cross(forward, [0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]);
        let up = cross(right, forward);
        let tan = (camera.fov.to_radians() * 0.5).tan();
        let aspect = f64::from(size[0]) / f64::from(size[1]);
        for actor in &film.people {
            for z in [0.0, actor.head_height] {
                let mut point = actor.place.position;
                point[2] += z;
                let ray = sub(point, camera.position);
                let depth = dot(ray, forward);
                assert!(depth > 0.0);
                assert!(dot(ray, right).abs() < depth * tan * aspect);
                assert!(dot(ray, up).abs() < depth * tan);
            }
        }
        if shape == Shape::Tall {
            assert_ne!(previous, Some(camera.position));
        }
        previous = Some(camera.position);
        for shot in &shots {
            film.shots = vec![shot.clone()];
            let camera = evaluate(&film, 2.0, size).camera;
            assert!(camera.position.into_iter().all(f64::is_finite));
            assert_ne!(camera.position, camera.target);
        }
    }
}

#[test]
fn auto_cut_alternates_and_word_drag_moves_the_transition() {
    let mut film = talking();
    let first = film.people[0].id;
    film.lines[1].person = first;
    film.lines[1].words = vec![Word {
        text: "word".into(),
        span: span(0.5, 0.9),
    }];
    let shots = cut_for_me(&film).unwrap();
    assert_eq!(shots.len(), 2);
    assert_ne!(shots[0].camera, shots[1].camera);
    near(shots[0].at, film.range.from);
    let cut = shots[1].at;
    near(cut, film.lines[1].span.from + 0.5);
    let mut edited = shots[1].clone();
    edited.at = cut - 0.15;
    edited.comes_in = Arrival::ThroughBlack { seconds: 0.8 };
    film.shots = vec![shots[0].clone(), edited];
    let mut steps = History::new(film);
    steps
        .apply(
            "Snap to word",
            Command::MoveCut {
                shot: shots[1].id,
                to: cut + 0.1,
                tolerance: 0.2,
            },
        )
        .unwrap();
    let before = evaluate(steps.film(), cut - 0.2, Shape::Tall.size());
    let after = evaluate(steps.film(), cut, Shape::Tall.size());
    assert_eq!(before.shot, Some(shots[0].id));
    assert_eq!(after.shot, Some(shots[1].id));
    near(before.fades[0].opacity, 0.5);
    near(after.fades[0].opacity, 1.0);
}

#[test]
fn camera_shake_and_focus_follow_the_current_talker() {
    let mut film = talking();
    let mut shot = suggested_shots(&film, 0.0).remove(4);
    let ShotCamera::Suggested { changes, .. } = &mut shot.camera else {
        unreachable!()
    };
    changes.focus = Some(Focus {
        distance: 2.0,
        blur: 0.5,
        on: None,
        follows_talker: true,
    });
    changes.shake = Some(Shake {
        shift: 0.1,
        turn: 0.02,
        rate: 3.0,
        seed: 9,
    });
    film.lines
        .iter_mut()
        .for_each(|line| line.text = "Something".into());
    film.shots = vec![shot];
    let frame = evaluate(&film, 6.0, Shape::Square.size());
    assert_eq!(frame.camera.focus.unwrap().on, Some(film.people[1].id));
    assert_eq!(evaluate(&film, 6.0, Shape::Square.size()), frame);
    let first = evaluate(&film, 2.0, Shape::Square.size());
    assert_eq!(first.camera.focus.unwrap().on, Some(film.people[0].id));
    assert_ne!(first.camera.position, frame.camera.position);
}

#[test]
fn audio_plan_trims_export_and_ducks_only_under_audible_dialogue() {
    let mut film = talking();
    film.range = span(2.0, 8.0);
    let recording = film.next_id();
    film.recordings.push(Recording {
        id: recording,
        name: "Invented samples".into(),
        sample_rate: 8,
        channels: 1,
        samples: vec![0; 24].into(),
    });
    film.lines[0].audio = Some(AudioSource::Recording { id: recording });
    film.lines[0].span = span(1.0, 4.5);
    film.lines[1].span = span(3.9, 5.0);
    film.lines[1].audio = Some(game_sound("invented line"));
    film.music.push(AudioCue {
        id: recording + 1,
        source: game_sound("invented music"),
        span: span(1.0, 10.0),
        offset: 0.25,
        gain: 0.8,
        looped: true,
    });
    film.sounds.push(AudioCue {
        id: recording + 2,
        source: game_sound("invented effect"),
        span: span(6.0, 9.0),
        offset: 0.0,
        gain: 0.5,
        looped: false,
    });
    film.check().unwrap();
    let plan = sound_plan(&film);
    assert_eq!(plan.duration, 6.0);
    let first_line = &plan.cues[0];
    assert_eq!(first_line.span, span(0.0, 2.0));
    assert_eq!(first_line.offset, 1.0);
    let music = &plan.cues[1];
    assert_eq!(music.bus, Bus::Music);
    assert_eq!(music.span, span(0.0, 6.0));
    assert_eq!(music.offset, 1.25);
    for time in [0.0, 1.95, 2.6] {
        assert!((plan.gain_at(music, time) - 0.8 * 0.31).abs() < 1e-6);
    }
    assert!(plan.gain_at(music, 3.11) > plan.gain_at(music, 3.0));
    assert_eq!(plan.gain_at(music, 4.0), 0.8);
    let sound = &plan.cues[3];
    assert_eq!(sound.span, span(4.0, 6.0));
    assert_eq!(plan.gain_at(sound, 6.0), 0.0);
}

#[test]
fn timed_speech_uses_local_wave_and_seconds() {
    let wave = sound_edit::Wave {
        channels: 1,
        rate: 6000,
        pcm: (0..10000)
            .map(|i| ((i as f64 * 0.21).sin() * 4000.0) as i16)
            .collect(),
    };
    let mut film = talking();
    film.lines[0].text = "Only words".into();
    film.lines[0].time_speech(&wave).unwrap();
    film.check().unwrap();
    let line = &film.lines[0];
    near(line.span.duration(), 10000.0 / 6000.0);
    assert_eq!(line.words.len(), 2);
    assert!(line.words[1].span.to <= line.span.duration() + 1e-9);
    assert!(line.mouth.as_ref().is_some_and(|mouth| !mouth.is_empty()));
}
