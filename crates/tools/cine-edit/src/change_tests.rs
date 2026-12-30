use key_curves::{Ease, Keyed};

use crate::timeline::*;
use crate::timeline_tests::{blank, point_shot, ramp};
use crate::{Change, Edge, Ripple};

fn shot(at: u32, len: u32) -> Change {
    Change::AddClip {
        track: None,
        actor: None,
        name: Some(format!("shot_{at}")),
        at,
        len,
        fade_in: Fade::default(),
        fade_out: Fade::default(),
        ripple: Ripple::Off,
        what: point_shot("wide"),
    }
}

/// The clips of the first track of a kind: name, start and end.
fn laid(line: &Timeline, kind: Kind) -> Vec<(String, u32, u32)> {
    let track = line.main.tracks.iter().find(|t| t.kind == kind);
    let clips = track.map(|t| t.clips.as_slice()).unwrap_or_default();
    clips
        .iter()
        .map(|c| (c.name.clone(), c.at, c.end()))
        .collect()
}

fn row(clips: &[(&str, u32, u32)]) -> Vec<(String, u32, u32)> {
    clips
        .iter()
        .map(|(n, a, b)| ((*n).to_owned(), *a, *b))
        .collect()
}

#[test]
fn a_clip_makes_the_track_it_needs() {
    let mut line = Timeline::new();
    let made = line.apply(&[shot(0, 30), shot(30, 30)]).unwrap();
    // The track, then both clips: the second goes on the same track.
    assert_eq!(made.len(), 3);
    assert_eq!(line.main.tracks.len(), 1);
    assert_eq!(
        laid(&line, Kind::Camera),
        row(&[("shot_0", 0, 30), ("shot_30", 30, 60)])
    );
}

#[test]
fn an_edit_that_fails_changes_nothing() {
    let mut line = Timeline::new();
    line.apply(&[shot(0, 30)]).unwrap();
    let was = line.clone();
    let bad = Change::Split { clip: 99, at: 10 };
    let why = line.apply(&[shot(30, 30), bad]).unwrap_err();
    assert!(why.contains("99"), "{why}");
    assert_eq!(line, was);
}

#[test]
fn the_line_between_two_shots_moves_both() {
    let mut line = Timeline::new();
    let made = line.apply(&[shot(0, 30), shot(30, 30)]).unwrap();
    let (left, right) = (made[1], made[2]);
    let roll = |to| Change::Roll { left, right, to };
    line.apply(&[roll(40)]).unwrap();
    assert_eq!(
        laid(&line, Kind::Camera),
        row(&[("shot_0", 0, 40), ("shot_30", 40, 60)])
    );
    // Neither is left with nothing.
    line.apply(&[roll(500)]).unwrap();
    assert_eq!(
        laid(&line, Kind::Camera),
        row(&[("shot_0", 0, 59), ("shot_30", 59, 60)])
    );
    let gap = Change::Trim {
        clip: left,
        edge: Edge::End,
        to: 20,
        ripple: Ripple::Off,
    };
    let why = line.apply(&[gap, roll(30)]).unwrap_err();
    assert!(why.contains("don't meet"), "{why}");
}

#[test]
fn a_copy_goes_after_and_what_is_later_moves_along() {
    let mut line = Timeline::new();
    let made = line.apply(&[shot(0, 30), shot(30, 60)]).unwrap();
    let copies = line
        .apply(&[Change::Duplicate {
            clips: vec![made[1]],
        }])
        .unwrap();
    assert_eq!(copies.len(), 1);
    assert!(!made.contains(&copies[0]));
    assert_eq!(
        laid(&line, Kind::Camera),
        row(&[("shot_0", 0, 30), ("shot_0", 30, 60), ("shot_30", 60, 120)])
    );
}

#[test]
fn a_copied_title_gets_a_name_of_its_own() {
    let mut line = Timeline::new();
    let what = What::Title(TitleCard {
        title: "the_lake".into(),
        text: "The lake".into(),
    });
    let made = line
        .apply(&[Change::AddClip {
            track: None,
            actor: None,
            name: None,
            at: 0,
            len: 30,
            fade_in: Fade::default(),
            fade_out: Fade::default(),
            ripple: Ripple::Off,
            what,
        }])
        .unwrap();
    line.apply(&[Change::Duplicate {
        clips: vec![made[1]],
    }])
    .unwrap();
    let names: Vec<&str> = line.main.tracks[0]
        .clips
        .iter()
        .filter_map(|c| match &c.what {
            What::Title(t) => Some(t.title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["the_lake", "the_lake_2"]);
}

#[test]
fn a_key_is_set_moved_and_taken_away_by_the_time_of_the_cinematic() {
    let mut line = Timeline::new();
    let mut camera = Camera::new(Stand::Point {
        point: "wide".into(),
    });
    camera.fov = Some(ramp(70.0, 50.0, 20.0));
    let made = line.apply(&[shot(0, 30), shot(30, 60)]).unwrap();
    let clip = made[2];
    let keys = |line: &Timeline| -> Vec<(f64, f64)> {
        let clip = line.main.clip(clip).unwrap();
        let What::Camera(c) = &clip.what else {
            panic!("not a shot")
        };
        let curve = c.fov.as_ref().and_then(|f| f.curve());
        curve.map_or_else(Vec::new, |c| {
            c.keys().iter().map(|k| (k.at, k.value)).collect()
        })
    };
    let prop = || "fov".to_owned();
    line.apply(&[
        Change::SetClip {
            clip,
            name: None,
            mute: None,
            fade_in: None,
            fade_out: None,
            what: Some(What::Camera(camera)),
        },
        // Tick 40 is 10 into the clip.
        Change::SetProp {
            clip,
            prop: prop(),
            at: 40,
            value: vec![30.0],
            key: true,
            ease: Some(Ease::EaseInOut),
        },
        Change::MoveKey {
            clip,
            prop: prop(),
            from: 50,
            to: 60,
            value: Some(vec![45.0]),
        },
    ])
    .unwrap();
    assert_eq!(keys(&line), [(0.0, 70.0), (10.0, 30.0), (30.0, 45.0)]);
    let remove = |at| Change::RemoveKey {
        clip,
        prop: prop(),
        at,
    };
    line.apply(&[remove(30), remove(40)]).unwrap();
    assert_eq!(keys(&line), [(30.0, 45.0)]);
    // Without its last key the lens is one value.
    line.apply(&[remove(60)]).unwrap();
    let What::Camera(c) = &line.main.clip(clip).unwrap().what else {
        panic!("not a shot")
    };
    assert_eq!(c.fov, Some(Keyed::Fixed(45.0)));
    let why = line.apply(&[remove(60)]).unwrap_err();
    assert!(why.contains("no keys"), "{why}");
    let three = Change::SetProp {
        clip,
        prop: prop(),
        at: 40,
        value: vec![1.0, 2.0, 3.0],
        key: false,
        ease: None,
    };
    assert!(line.apply(&[three]).is_err());
}

#[test]
fn a_shot_with_the_game_s_lens_gets_its_own_from_the_first_key() {
    let mut line = Timeline::new();
    let made = line.apply(&[shot(0, 60)]).unwrap();
    let clip = *made.last().unwrap();
    let key = |prop: &str, at, value| Change::SetProp {
        clip,
        prop: prop.into(),
        at,
        value,
        key: true,
        ease: None,
    };
    line.apply(&[key("fov", 2, vec![80.0]), key("fov", 26, vec![30.0])])
        .unwrap();
    let What::Camera(camera) = &line.main.clip(clip).unwrap().what else {
        panic!("not a shot")
    };
    let keys = camera.fov.as_ref().and_then(|f| f.curve()).unwrap().keys();
    assert_eq!(keys.first().map(|k| k.value), Some(80.0));
    assert_eq!(keys.last().map(|k| k.value), Some(30.0));
    assert!(line.apply(&[key("roll", 2, vec![1.0])]).is_err());
}

#[test]
fn an_actor_comes_with_tracks_and_takes_them_away() {
    let mut line = Timeline::new();
    let miranda = Actor {
        name: "miranda".into(),
        object: "miranda".into(),
        tag: None,
        position: [1.0, 2.0, 3.0],
        yaw: 0.0,
    };
    line.apply(&[Change::AddActor {
        actor: miranda.clone(),
    }])
    .unwrap();
    let kinds: Vec<Kind> = line.main.tracks.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [Kind::Folder, Kind::Body]);
    let says = What::Dialogue(Line {
        sound: "sound\\line".into(),
        speaker: Some("miranda".into()),
        subtitle: String::new(),
    });
    let line_of = Change::AddClip {
        track: None,
        actor: Some("miranda".into()),
        name: None,
        at: 0,
        len: 30,
        fade_in: Fade::default(),
        fade_out: Fade::default(),
        ripple: Ripple::Off,
        what: says,
    };
    line.apply(&[line_of]).unwrap();
    assert_eq!(line.main.tracks[2].within, Some(line.main.tracks[0].id));
    let to = Actor {
        name: "keyes".into(),
        ..miranda
    };
    line.apply(&[Change::SetActor {
        actor: "miranda".into(),
        to,
    }])
    .unwrap();
    assert_eq!(line.main.tracks[0].name, "keyes");
    let What::Dialogue(l) = &line.main.tracks[2].clips[0].what else {
        panic!("not a line")
    };
    assert_eq!(l.speaker.as_deref(), Some("keyes"));
    line.apply(&[Change::RemoveActor {
        actor: "keyes".into(),
    }])
    .unwrap();
    assert!(line.cast.is_empty() && line.main.tracks.is_empty());
}

#[test]
fn a_locked_track_only_unlocks() {
    let mut line = Timeline::new();
    let made = line.apply(&[shot(0, 30)]).unwrap();
    let set = |name: Option<&str>, lock| Change::SetTrack {
        track: made[0],
        name: name.map(str::to_owned),
        mute: None,
        solo: None,
        lock,
    };
    line.apply(&[set(None, Some(true))]).unwrap();
    assert!(line.apply(&[set(Some("Shots"), None)]).is_err());
    line.apply(&[set(Some("Shots"), Some(false))]).unwrap();
    assert_eq!(line.main.tracks[0].name, "Shots");
}

#[test]
fn a_change_reads_from_what_an_agent_writes() {
    let text = r#"
- {do: add_clip, name: lake_low, at: 0, len: 90, what: {kind: camera, stand: {by: point, point: wide}, fov: 48}}
- {do: add_mark, from: 30, text: here}
- {do: length, ticks: 120}
"#;
    let changes: Vec<Change> = serde_yaml_ng::from_str(text).unwrap();
    let mut doc = blank();
    let mut line = doc.to_timeline();
    let made = line.apply(&changes).unwrap();
    assert_eq!(made.len(), 3);
    doc = doc.with_timeline(line);
    doc.check().unwrap();
    assert_eq!(doc.ticks(), 120);
    let odd: Result<Change, _> = serde_yaml_ng::from_str("{do: split, clip: 1, tick: 3}");
    assert!(odd.is_err());
}
