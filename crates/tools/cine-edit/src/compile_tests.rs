use key_curves::{Ease, Keyed};

use crate::doc::{Cinematic, Key, Shot, Title};
use crate::play::Player;
use crate::timeline::*;
use crate::timeline_tests::{add, blank, every_kind, point_shot, ramp, travel};
use crate::{LIMITS, Limit};

fn with(build: impl FnOnce(&mut Timeline)) -> Cinematic {
    let mut doc = blank();
    build(doc.timeline.as_mut().unwrap());
    doc.check().unwrap();
    doc
}

/// The calls of a compiled document with the tick each runs at.
fn calls(doc: &Cinematic) -> Vec<(u32, String)> {
    let mut clock = 0;
    let mut calls = Vec::new();
    for line in doc.compiled().source.lines().skip(1) {
        let line = line.trim();
        if let Some(ticks) = line
            .strip_prefix("(sleep ")
            .and_then(|l| l.strip_suffix(')'))
        {
            clock += ticks.parse::<u32>().unwrap();
        } else if line != ")" {
            calls.push((clock, line.to_owned()));
        }
    }
    calls
}

fn has(doc: &Cinematic, tick: u32, call: &str) {
    let calls = calls(doc);
    assert!(
        calls.iter().any(|(t, c)| *t == tick && c == call),
        "no {call} at {tick} in {calls:#?}"
    );
}

#[test]
fn shots_compile_the_same_as_clips() {
    let mut doc = blank();
    doc.timeline = None;
    let key = |k: u32| Key {
        position: [k as f32, 0.0, 0.0],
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
            travel: 15,
        },
        Shot::Animation {
            source: "dolly.jma".into(),
            anchor: Some("mark".into()),
            keys: (0..12).map(key).collect(),
        },
    ];
    doc.titles = vec![Title {
        name: "chapter".into(),
        text: "One".into(),
        tick: 60,
        seconds: [0.5, 2.0, 0.5],
    }];
    let shots = doc.compiled();
    let clips = doc.with_timeline(doc.to_timeline()).compiled();
    assert_eq!(clips.source, shots.source);
    assert_eq!(
        (clips.shot_of, clips.titles, clips.flags),
        (shots.shot_of, shots.titles, shots.flags)
    );
    assert_eq!(clips.points.len(), shots.points.len());
    for (a, b) in clips.points.iter().zip(&shots.points) {
        assert_eq!(a.name, b.name);
        for (x, y) in a
            .position
            .iter()
            .chain(&a.orientation)
            .zip(b.position.iter().chain(&b.orientation))
        {
            assert!((x - y).abs() <= 1e-5, "{}: {x} and {y}, limit 1e-5", a.name);
        }
    }
}

#[test]
fn a_moving_camera_becomes_points_along_its_way() {
    let doc = with(|l| {
        let path = Stand::Path(travel([0.0; 3], [12.0, 0.0, 0.0], 12.0));
        let mut shot = Camera::new(path);
        shot.fov = Some(ramp(70.0, 58.0, 12.0));
        add(l, MAIN, 0, 13, What::Camera(shot));
    });
    let out = doc.compiled();
    let made: Vec<(&str, f32)> = out.points[2..]
        .iter()
        .map(|p| (p.name.as_str(), p.position[0]))
        .collect();
    let want = [
        ("test_0_0", 0.0),
        ("test_0_1", 5.0),
        ("test_0_2", 10.0),
        ("test_0_3", 12.0),
    ];
    for (made, want) in made.iter().zip(&want) {
        assert_eq!(made.0, want.0);
        assert!((made.1 - want.1).abs() < 1e-5, "{made:?}, want {want:?}");
    }
    assert_eq!(made.len(), 4);
    has(&doc, 0, "(camera_set test_0_0 0)");
    has(&doc, 0, "(camera_set test_0_1 5)");
    has(&doc, 10, "(camera_set test_0_3 2)");
    has(&doc, 0, "(camera_set_field_of_view 65 5)");
    has(&doc, 10, "(camera_set_field_of_view 58 2)");
    has(&doc, 13, "(camera_set_field_of_view 70 0)");
    assert!(out.limits.iter().all(|l| !l.lost) && !out.limits.is_empty());
}

#[test]
fn a_still_camera_is_one_call() {
    let doc = with(|l| {
        let mut shot = Camera::new(Stand::Point {
            point: "wide".into(),
        });
        shot.look = Some(Look::Flag {
            flag: "mark".into(),
        });
        shot.focus = Some(Focus {
            distance: Keyed::Fixed(4.5),
            blur: Keyed::Fixed(0.5),
        });
        add(l, MAIN, 0, 100, What::Camera(shot));
    });
    let sets = calls(&doc)
        .iter()
        .filter(|(_, c)| c.starts_with("(camera_set "))
        .count();
    assert_eq!(sets, 1);
    has(&doc, 0, "(cinematic_screen_effect_start true)");
    has(
        &doc,
        0,
        "(cinematic_screen_effect_set_depth_of_field 4.5 0.5 0.5 0 0.5 0.5 0)",
    );
    has(&doc, 100, "(cinematic_screen_effect_stop)");
}

#[test]
fn an_animation_plays_from_an_object_of_the_level() {
    let from = |looped| {
        What::Body(Body::Animation {
            graph: r"objects\chief".into(),
            animation: "steps".into(),
            looped,
            anchor: Some(Anchor {
                object: "anchor_one".into(),
                position: [3.0, 4.0, 5.0],
                yaw: 0.5,
            }),
        })
    };
    let doc = with(|l| {
        add(l, MAIN, 0, 30, from(false));
        add(l, MAIN, 40, 30, from(true));
    });
    has(
        &doc,
        0,
        r#"(custom_animation_relative chief_object "objects\\chief" "steps" false anchor_one)"#,
    );
    has(
        &doc,
        40,
        r#"(custom_animation_relative_loop chief_object "objects\\chief" "steps" false anchor_one)"#,
    );
    // He is in its frame while it plays, and where he stands between.
    let player = Player::new(&doc).unwrap();
    let place = |t| player.at(t).actors[0].position;
    assert_eq!(place(10.0), [3.0, 4.0, 5.0]);
    assert_eq!(player.at(10.0).actors[0].yaw, 0.5);
    assert_ne!(place(35.0), [3.0, 4.0, 5.0]);
    let mut bad = doc.clone();
    let line = bad.timeline.as_mut().unwrap();
    for c in line.main.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        if let What::Body(Body::Animation {
            anchor: Some(a), ..
        }) = &mut c.what
        {
            a.object = "two words".into();
        }
    }
    assert!(bad.check().unwrap_err().contains("two words"));
}

#[test]
fn an_actor_acts() {
    let doc = with(|l| {
        let walk = Body::Animation {
            graph: r"objects\chief".into(),
            animation: "walk".into(),
            looped: true,
            anchor: None,
        };
        let wave = Body::Animation {
            graph: r"objects\chief".into(),
            animation: "wave".into(),
            looped: false,
            anchor: None,
        };
        add(l, MAIN, 0, 30, What::Body(walk));
        let clip = add(l, MAIN, 30, 20, What::Body(wave));
        clip.from = 4.0;
        clip.fade_in = Fade {
            ticks: 5,
            ease: Ease::Linear,
        };
        add(
            l,
            MAIN,
            60,
            30,
            What::Body(Body::Recording {
                recording: "chief_run".into(),
            }),
        );
        add(
            l,
            MAIN,
            10,
            10,
            What::Move(Move {
                travel: travel([5.0, 0.0, 0.0], [9.0, 0.0, 0.0], 10.0),
                yaw: None,
            }),
        );
        add(
            l,
            MAIN,
            5,
            10,
            What::Face(Face {
                mouth: None,
                expression: Some("angry".into()),
            }),
        );
    });
    has(&doc, 0, "(object_create chief_object)");
    has(&doc, 0, "(object_teleport chief_object test_f1)");
    has(
        &doc,
        0,
        r#"(custom_animation_loop chief_object "objects\\chief" "walk" false)"#,
    );
    has(
        &doc,
        30,
        r#"(unit_custom_animation_at_frame chief_object "objects\\chief" "wave" true 4)"#,
    );
    has(&doc, 50, "(unit_stop_custom_animation chief_object)");
    has(&doc, 60, "(recording_play chief_object chief_run)");
    has(&doc, 90, "(recording_kill chief_object)");
    // On its way the build's own animation has the body, and then the walk
    // starts again where the actor has come to.
    has(&doc, 10, "(object_teleport chief_object test_f2)");
    has(
        &doc,
        10,
        r#"(custom_animation chief_object "cinematics\\test\\chief_walk" "walk" false)"#,
    );
    has(&doc, 20, "(unit_stop_custom_animation chief_object)");
    has(&doc, 20, "(object_teleport chief_object test_f3)");
    has(
        &doc,
        20,
        r#"(custom_animation_loop chief_object "objects\\chief" "walk" false)"#,
    );
    has(
        &doc,
        5,
        r#"(unit_set_emotional_state chief_object "angry" 1 0)"#,
    );
    has(
        &doc,
        15,
        r#"(unit_set_emotional_state chief_object "angry" 0 0)"#,
    );
    let stops = calls(&doc)
        .iter()
        .filter(|(_, c)| c.starts_with("(unit_stop"))
        .count();
    assert_eq!(stops, 2, "after the way, and the wave takes the walk over");
    let out = doc.compiled();
    let along: Vec<f32> = out.flags[2..].iter().map(|f| f.position[0]).collect();
    assert_eq!(along.len(), 2);
    for (made, want) in along.iter().zip([5.0, 9.0]) {
        assert!(
            (made - want).abs() < 1e-5,
            "{made}, want {want} within 1e-5"
        );
    }
    assert_eq!(out.walks.len(), 1);
    let lost: Vec<&Limit> = out.limits.iter().filter(|l| l.lost).collect();
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn sounds_effects_fades_and_the_sun() {
    let doc = with(|l| {
        let tag = |looped| SoundSource::Tag {
            sound: r"sound\wind".into(),
            looped,
        };
        add(
            l,
            MAIN,
            0,
            20,
            What::Sound(Sound {
                source: tag(false),
                volume_db: Keyed::Fixed(-20.0),
            }),
        );
        let clip = add(
            l,
            MAIN,
            30,
            20,
            What::Sound(Sound {
                source: tag(true),
                volume_db: Keyed::Fixed(0.0),
            }),
        );
        clip.fade_out = Fade {
            ticks: 10,
            ease: Ease::Linear,
        };
        let line = Line {
            sound: r"sound\hello".into(),
            speaker: Some("chief".into()),
            subtitle: String::new(),
        };
        add(l, MAIN, 7, 20, What::Dialogue(line));
        let spot = Spot::Place {
            position: Keyed::Fixed([1.0, 2.0, 3.0]),
            turn: Keyed::Fixed([0.0; 3]),
        };
        add(
            l,
            MAIN,
            9,
            5,
            What::Effect(Effect {
                effect: r"effects\dust".into(),
                spot,
            }),
        );
        let spot = Spot::Actor {
            actor: "chief".into(),
            marker: "head".into(),
        };
        add(
            l,
            MAIN,
            9,
            5,
            What::Effect(Effect {
                effect: r"effects\spark".into(),
                spot,
            }),
        );
        let clip = add(
            l,
            MAIN,
            40,
            30,
            What::Fade(Colour {
                colour: [1.0, 0.5, 0.0],
                amount: Keyed::Fixed(1.0),
            }),
        );
        clip.fade_in.ticks = 15;
        clip.fade_out.ticks = 10;
        add(
            l,
            MAIN,
            0,
            11,
            What::TimeOfDay(TimeOfDay {
                hour: ramp(23.0, 25.0, 10.0),
            }),
        );
    });
    has(&doc, 0, r#"(sound_impulse_start "sound\\wind" none 0.1)"#);
    has(&doc, 30, r#"(sound_looping_start "sound\\wind" none 1)"#);
    has(&doc, 45, r#"(sound_looping_set_scale "sound\\wind" 0.5)"#);
    has(&doc, 50, r#"(sound_looping_stop "sound\\wind")"#);
    has(
        &doc,
        7,
        r#"(sound_impulse_start "sound\\hello" chief_object 1)"#,
    );
    has(&doc, 9, r#"(effect_new "effects\\dust" test_f1)"#);
    has(
        &doc,
        9,
        r#"(effect_new_on_object_marker "effects\\spark" chief_object "head")"#,
    );
    has(&doc, 40, "(fade_out 1 0.5 0 15)");
    has(&doc, 60, "(fade_in 1 0.5 0 10)");
    has(&doc, 0, "(time_of_day_speed 0)");
    has(&doc, 0, "(time_of_day_set 23)");
    has(&doc, 5, "(time_of_day_set 0)");
    has(&doc, 10, "(time_of_day_set 1)");
    let limits = doc.compiled().limits;
    assert!(limits.is_empty(), "{limits:?}");
}

#[test]
fn a_nested_sequence_is_laid_out_in_the_script() {
    let doc = with(|l| {
        l.sequences.insert("inner".into(), Sequence::default());
        add(l, "inner", 0, 10, point_shot("wide"));
        add(l, "inner", 10, 10, point_shot("close"));
        add(
            l,
            "inner",
            12,
            1,
            What::Event(Event {
                call: "(print hello)".into(),
            }),
        );
        add(
            l,
            MAIN,
            20,
            20,
            What::Sequence(Nested {
                sequence: "inner".into(),
            }),
        );
    });
    has(&doc, 20, "(camera_set wide 0)");
    has(&doc, 30, "(camera_set close 0)");
    has(&doc, 32, "(print hello)");
}

#[test]
fn what_the_game_cannot_play_is_said() {
    let kinds: std::collections::BTreeSet<Kind> = LIMITS.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds.len(), Kind::ALL.len(), "every kind has its say");
    let out = every_kind().compiled();
    let lost: std::collections::BTreeSet<Kind> = out
        .limits
        .iter()
        .filter(|l| l.lost)
        .filter_map(|l| l.kind)
        .collect();
    assert!(lost.is_empty(), "every kind is played: {lost:?}");
    let mut seen: Vec<&Limit> = Vec::new();
    for l in &out.limits {
        assert!(!seen.contains(&l), "said twice: {l:?}");
        seen.push(l);
    }
}

#[test]
fn a_script_compiles_the_same_every_time_and_only_uses_names_it_has() {
    let doc = every_kind();
    let out = doc.compiled();
    assert_eq!(out, doc.compiled());
    for (_, call) in calls(&doc) {
        let words: Vec<&str> = call.trim_matches(['(', ')']).split(' ').collect();
        let known = match words[0] {
            "camera_set" => out.points.iter().any(|p| p.name == words[1]),
            "object_teleport" | "effect_new" => out.flags.iter().any(|f| f.name == words[2]),
            "cinematic_set_title" => out.titles.iter().any(|t| t.name == words[1]),
            _ => true,
        };
        assert!(known, "{call}");
    }
    let mut names: Vec<_> = out.points.iter().map(|p| &p.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), out.points.len());
}

#[test]
fn somebody_the_build_places_is_made_and_taken_away() {
    let mut doc = blank();
    let line = doc.timeline.as_mut().unwrap();
    line.cast[0].tag = Some(r"bipd:objects\chief".into());
    add(line, MAIN, 0, 60, point_shot("wide"));
    doc.check().unwrap();
    has(&doc, 0, "(object_create chief_object)");
    has(&doc, 60, "(object_destroy chief_object)");
    let out = doc.compiled();
    assert!(
        out.end_source.contains("(object_destroy chief_object)"),
        "{}",
        out.end_source
    );

    for bad in ["objects\\chief", "biped:objects\\chief", "bipd:"] {
        let line = doc.timeline.as_mut().unwrap();
        line.cast[0].tag = Some(bad.into());
        assert!(doc.check().unwrap_err().contains("a tag is"), "{bad}");
    }
}

#[test]
fn what_changes_the_world_is_listed() {
    let quiet = with(|l| {
        add(l, MAIN, 0, 60, point_shot("wide"));
        add(
            l,
            MAIN,
            0,
            10,
            What::TimeOfDay(TimeOfDay {
                hour: Keyed::Fixed(6.0),
            }),
        );
    });
    let world = quiet.compiled().world;
    assert!(world.is_empty(), "{world:?}");

    // A call written by hand counts, whatever it is.
    let loud = with(|l| {
        add(l, MAIN, 0, 60, point_shot("wide"));
        let call = "(sound_impulse_stop a)".to_owned();
        add(l, MAIN, 20, 1, What::Event(Event { call }));
    });
    assert_eq!(
        loud.compiled().world,
        [(20, "(sound_impulse_stop a)".to_owned())]
    );
}

#[test]
fn the_end_script_puts_back_what_was_on() {
    let doc = with(|l| {
        let mut shot = Camera::new(Stand::Point {
            point: "wide".into(),
        });
        shot.fov = Some(Keyed::Fixed(40.0));
        add(l, MAIN, 0, 60, What::Camera(shot));
        let source = SoundSource::Tag {
            sound: r"sound\wind".into(),
            looped: true,
        };
        add(
            l,
            MAIN,
            0,
            60,
            What::Sound(Sound {
                source,
                volume_db: Keyed::Fixed(0.0),
            }),
        );
    });
    assert_eq!(doc.end_script(), "test_end");
    assert_eq!(
        doc.compiled().end_source,
        r#"(script static void test_end
    (camera_set_field_of_view 70 0)
    (sound_looping_stop "sound\\wind")
    (camera_control false)
    (cinematic_stop)
)
"#
    );
}

fn mix(name: &str, volume_db: f64) -> What {
    What::Sound(Sound {
        source: SoundSource::Mix { mix: name.into() },
        volume_db: Keyed::Fixed(volume_db),
    })
}

#[test]
fn a_mix_is_trimmed_and_faded_in_a_sound_of_its_own() {
    let doc = with(|l| {
        let clip = add(l, MAIN, 10, 30, mix("sounds/The score", -20.0));
        clip.from = 45.0;
        clip.fade_out = Fade {
            ticks: 10,
            ease: Ease::Linear,
        };
    });
    has(
        &doc,
        10,
        r#"(sound_impulse_start "cinematics\\test\\the_score" none 1)"#,
    );
    let out = doc.compiled();
    assert!(out.limits.is_empty(), "{:?}", out.limits);
    assert!(out.world.is_empty(), "{:?}", out.world);
    let [sound] = &out.sounds[..] else {
        panic!("{:?}", out.sounds)
    };
    assert_eq!(sound.tag, r"cinematics\test\the_score");
    assert_eq!(sound.file(), "sounds/The score.mix.yaml");
    assert_eq!(sound.from, 1.5);
    // A tenth as loud, and gone at the end: a gain for each tick's two ends.
    assert_eq!(sound.gains.len(), 31);
    for (i, want) in [(0, 0.1), (20, 0.1), (25, 0.05), (30, 0.0)] {
        let gain = sound.gains[i];
        assert!((gain - want).abs() < 1e-9, "{gain} at tick {i}, not {want}");
    }
}

#[test]
fn clips_that_sound_the_same_share_one_sound() {
    let doc = with(|l| {
        add(l, MAIN, 0, 30, mix("score", 0.0));
        add(l, MAIN, 60, 30, mix("score", 0.0));
        add(l, MAIN, 120, 30, mix("score", -6.0));
        add(l, MAIN, 180, 30, mix("other/score.mix.yaml", 0.0));
    });
    let out = doc.compiled();
    let tags: Vec<&str> = out.sounds.iter().map(|s| s.tag.as_str()).collect();
    assert_eq!(
        tags,
        [
            r"cinematics\test\score",
            r"cinematics\test\score_2",
            r"cinematics\test\score_3"
        ]
    );
    has(
        &doc,
        60,
        r#"(sound_impulse_start "cinematics\\test\\score" none 1)"#,
    );
    assert_eq!(out.sounds[2].file(), "other/score.mix.yaml");
}

#[test]
fn a_line_shows_its_subtitle_for_as_long_as_its_clip() {
    let say = |subtitle: &str| {
        What::Dialogue(Line {
            sound: r"sound\hello".into(),
            speaker: Some("chief".into()),
            subtitle: subtitle.into(),
        })
    };
    let doc = with(|l| {
        add(l, MAIN, 0, 45, say("Hello."));
        add(l, MAIN, 60, 30, say("  "));
        add(l, MAIN, 90, 30, say("Goodbye."));
        add(l, MAIN, 150, 30, say("Hello."));
    });
    has(&doc, 0, "(cinematic_subtitle test_line_1 1.5)");
    has(&doc, 90, "(cinematic_subtitle test_line_2 1)");
    has(&doc, 150, "(cinematic_subtitle test_line_1 1)");
    let out = doc.compiled();
    let said: Vec<_> = out
        .subtitles
        .iter()
        .map(|s| (s.name.as_str(), s.text.as_str()))
        .collect();
    assert_eq!(
        said,
        [("test_line_1", "Hello."), ("test_line_2", "Goodbye.")]
    );
    assert!(!out.source.contains("test_line_3"), "{}", out.source);
    assert!(out.limits.is_empty(), "{:?}", out.limits);

    let mut doc = blank();
    let line = doc.timeline.as_mut().unwrap();
    add(line, MAIN, 0, 45, say(&"a".repeat(256)));
    assert!(doc.check().unwrap_err().contains("at most 255"));
}

#[test]
fn a_weapon_is_made_put_in_the_hand_and_taken_away() {
    let smg = r"objects\weapons\smg";
    let hold = |weapon: Option<&str>| {
        What::Weapon(Weapon {
            weapon: weapon.map(str::to_owned),
        })
    };
    let doc = with(|l| {
        add(l, MAIN, 0, 20, hold(Some(smg)));
        add(l, MAIN, 20, 10, hold(Some(&format!("weap:{smg}"))));
        // Over the end of the one before, and then nothing, and then the
        // first again.
        add(l, MAIN, 25, 10, hold(Some(r"objects\weapons\pistol")));
        add(l, MAIN, 35, 10, hold(None));
        add(l, MAIN, 45, 15, hold(Some(smg)));
    });
    let held: Vec<(u32, String)> = calls(&doc)
        .into_iter()
        .filter(|(_, c)| c.contains("_held"))
        .collect();
    let smg_on = [
        "(object_create test_held)",
        r#"(objects_attach chief_object "right_hand" test_held "")"#,
    ];
    let pistol_on = [
        "(object_create test_held_2)",
        r#"(objects_attach chief_object "right_hand" test_held_2 "")"#,
    ];
    let want = [
        (0, smg_on[0]),
        (0, smg_on[1]),
        (25, "(object_destroy test_held)"),
        (25, pistol_on[0]),
        (25, pistol_on[1]),
        (35, "(object_destroy test_held_2)"),
        (45, smg_on[0]),
        (45, smg_on[1]),
        (60, "(object_destroy test_held)"),
    ];
    let want: Vec<(u32, String)> = want.iter().map(|(t, c)| (*t, (*c).to_owned())).collect();
    assert_eq!(held, want);

    let out = doc.compiled();
    assert_eq!(out.held.len(), 2);
    assert_eq!(out.held[0].weapon, smg);
    assert_eq!(out.held[0].by, "chief_object");
    for held in &out.held {
        let gone = format!("(object_destroy {})", held.object);
        assert!(out.end_source.contains(&gone), "{}", out.end_source);
    }
    let said: Vec<&Limit> = out.limits.iter().collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(!said[0].lost && said[0].kind == Some(Kind::Weapon));
}

fn light(spot: Spot, brightness: Keyed<f64>) -> What {
    What::Light(Light {
        spot,
        colour: Keyed::Fixed([1.0, 0.5, 0.0]),
        brightness,
        reach: Keyed::Fixed(4.0),
    })
}

/// The calls that name one of the lamps.
fn lamp_calls(doc: &Cinematic) -> Vec<(u32, String)> {
    let mut calls = calls(doc);
    calls.retain(|(_, c)| c.contains("_light"));
    calls
}

#[test]
fn a_light_is_a_lamp_the_script_makes_and_takes_away() {
    let here = Spot::Place {
        position: Keyed::Fixed([1.0, 2.0, 3.0]),
        turn: Keyed::Fixed([0.0; 3]),
    };
    let doc = with(|line| {
        add(line, MAIN, 0, 60, point_shot("wide"));
        add(line, MAIN, 10, 20, light(here, Keyed::Fixed(2.0)));
    });
    let out = doc.compiled();
    let [lamp] = &out.lamps[..] else {
        panic!("{:?}", out.lamps);
    };
    assert_eq!(lamp.look.colour, [1.0, 0.5, 0.0]);
    assert_eq!((lamp.look.brightness, lamp.look.reach), (2.0, 4.0));
    let at = out.flags.iter().find(|f| f.position == [1.0, 2.0, 3.0]);
    let at = &at.expect("a flag where the light is").name;
    let object = &lamp.object;
    let want = [
        (10, format!("(object_create {object})")),
        (10, format!("(object_teleport {object} {at})")),
        (30, format!("(object_destroy {object})")),
    ];
    assert_eq!(lamp_calls(&doc), want);
    // Stopped part way, it doesn't stay on.
    let gone = format!("(object_destroy {object})");
    assert!(out.end_source.contains(&gone), "{}", out.end_source);
    assert!(out.limits.is_empty(), "{:?}", out.limits);
}

#[test]
fn a_light_on_an_actor_is_tied_to_it_and_a_changing_one_has_a_lamp_a_look() {
    let on = Spot::Actor {
        actor: "chief".into(),
        marker: "head".into(),
    };
    let doc = with(|line| {
        add(line, MAIN, 0, 60, point_shot("wide"));
        add(line, MAIN, 0, 30, light(on.clone(), ramp(0.0, 2.0, 30.0)));
    });
    let out = doc.compiled();
    assert!(out.lamps.len() > 2, "{:?}", out.lamps);
    let bright: Vec<f64> = out.lamps.iter().map(|l| l.look.brightness).collect();
    assert!(bright.windows(2).all(|w| w[0] < w[1]), "{bright:?}");
    let calls = lamp_calls(&doc);
    for lamp in &out.lamps {
        let object = &lamp.object;
        let tied = format!(r#"(objects_attach chief_object "head" {object} "")"#);
        assert_eq!(calls.iter().filter(|(_, c)| *c == tied).count(), 1);
        let gone = format!("(object_destroy {object})");
        assert_eq!(calls.iter().filter(|(_, c)| *c == gone).count(), 1);
    }
    // As long as it changes, one lamp goes out when the next comes on.
    let shining = calls.iter().fold(0i32, |n, (_, c)| {
        let n =
            n + i32::from(c.contains("object_create")) - i32::from(c.contains("object_destroy"));
        assert!((0..=1).contains(&n), "{calls:?}");
        n
    });
    assert_eq!(shining, 0);

    let dark = with(|line| {
        add(line, MAIN, 0, 60, point_shot("wide"));
        add(line, MAIN, 0, 30, light(on, Keyed::Fixed(0.0)));
    });
    let dark = dark.compiled();
    assert!(dark.lamps.is_empty());
    assert!(
        dark.limits
            .iter()
            .any(|l| l.lost && l.kind == Some(Kind::Light))
    );
}
