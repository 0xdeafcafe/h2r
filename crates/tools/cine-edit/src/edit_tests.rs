use crate::play::Player;
use crate::timeline::*;
use crate::timeline_tests::{add, blank, every_kind, point_shot, travel};
use crate::{Edge, History, Ripple, Selection, Snap};

fn call(name: &str) -> What {
    What::Event(Event {
        call: format!("({name})"),
    })
}

fn card(name: &str) -> What {
    What::Title(TitleCard {
        title: name.into(),
        text: name.into(),
    })
}

/// Two script tracks: `a` at 0 to 10 and `b` at 20 to 30 on the first,
/// `c` at 15 to 25 on the second. Then their track and clip ids.
fn three() -> (Timeline, [u64; 2], [u64; 3]) {
    let mut line = Timeline::new();
    let mut e = line.edit(MAIN).unwrap();
    let first = e.add_track("One", Kind::Event, None).unwrap();
    let second = e.add_track("Two", Kind::Event, None).unwrap();
    let a = e.insert(first, "a", 0, 10, call("a")).unwrap();
    let b = e.insert(first, "b", 20, 10, call("b")).unwrap();
    let c = e.insert(second, "c", 15, 10, call("c")).unwrap();
    (line, [first, second], [a, b, c])
}

/// Each clip as its name, start and end, by track.
fn laid(line: &Timeline) -> Vec<Vec<(String, u32, u32)>> {
    let clips = |t: &Track| {
        t.clips
            .iter()
            .map(|c| (c.name.clone(), c.at, c.end()))
            .collect()
    };
    line.main.tracks.iter().map(clips).collect()
}

fn row(clips: &[(&str, u32, u32)]) -> Vec<(String, u32, u32)> {
    clips
        .iter()
        .map(|(n, a, b)| ((*n).to_owned(), *a, *b))
        .collect()
}

#[test]
fn moving_clips_and_what_is_later() {
    let (mut line, [_, second], [a, b, c]) = three();
    let mut e = line.edit(MAIN).unwrap();
    assert_eq!(e.move_clips(&[b, c], -40, None, Ripple::Off), Ok(-15));
    assert_eq!(e.move_clips(&[b], 5, Some(second), Ripple::Off), Ok(5));
    assert_eq!(
        laid(&line),
        [row(&[("a", 0, 10)]), row(&[("c", 0, 10), ("b", 10, 20)])]
    );

    let (mut line, _, [_, b, _]) = three();
    line.edit(MAIN)
        .unwrap()
        .move_clips(&[b], 5, None, Ripple::Tracks)
        .unwrap();
    assert_eq!(laid(&line)[0], row(&[("a", 0, 10), ("b", 25, 35)]));
    line.edit(MAIN)
        .unwrap()
        .move_clips(&[a], 100, None, Ripple::All)
        .unwrap();
    assert_eq!(
        laid(&line),
        [
            row(&[("a", 100, 110), ("b", 125, 135)]),
            row(&[("c", 115, 125)])
        ]
    );
}

#[test]
fn a_clip_only_goes_on_a_track_of_its_kind() {
    let (mut line, _, [a, ..]) = three();
    let mut e = line.edit(MAIN).unwrap();
    let camera = e.add_track("Camera", Kind::Camera, None).unwrap();
    assert!(
        e.move_clips(&[a], 0, Some(camera), Ripple::Off)
            .unwrap_err()
            .contains("only Camera clips")
    );
    assert!(
        e.insert(camera, "x", 0, 5, call("x"))
            .unwrap_err()
            .contains("can't go")
    );
}

#[test]
fn trimming_keeps_what_the_clip_shows_when() {
    let (mut line, _, [_, b, _]) = three();
    let mut e = line.edit(MAIN).unwrap();
    e.trim(b, Edge::Start, 24, Ripple::Off).unwrap();
    let clip = e.sequence().clip(b).unwrap();
    assert_eq!(
        (clip.at, clip.len, clip.from, clip.content(26.0)),
        (24, 6, 4.0, 6.0)
    );
    e.trim(b, Edge::Start, 18, Ripple::Off).unwrap();
    assert_eq!(e.sequence().clip(b).unwrap().from, -2.0);
    assert!(
        e.trim(b, Edge::End, 18, Ripple::Off)
            .unwrap_err()
            .contains("empty")
    );

    // With a ripple, `a` stays at the start and `b` follows its end.
    let (mut line, _, [a, _, _]) = three();
    let mut e = line.edit(MAIN).unwrap();
    e.trim(a, Edge::Start, 4, Ripple::Tracks).unwrap();
    assert_eq!(e.sequence().clip(a).unwrap().from, 4.0);
    assert_eq!(laid(&line)[0], row(&[("a", 0, 6), ("b", 16, 26)]));
    line.edit(MAIN)
        .unwrap()
        .trim(a, Edge::End, 9, Ripple::Tracks)
        .unwrap();
    assert_eq!(laid(&line)[0], row(&[("a", 0, 9), ("b", 19, 29)]));
}

#[test]
fn a_split_clip_plays_as_it_did() {
    let mut doc = every_kind();
    let was = Player::new(&doc).unwrap();
    let line = doc.timeline.as_mut().unwrap();
    let ids: Vec<(u64, Kind)> = line
        .main
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(|c| (c.id, c.what.kind()))
        .collect();
    for (id, kind) in ids {
        let mut e = line.edit(MAIN).unwrap();
        let at = e.sequence().clip(id).unwrap().at + 11;
        let split = e.split(id, at);
        assert_eq!(
            split.is_err(),
            matches!(kind, Kind::Event | Kind::Title),
            "{kind:?}"
        );
    }
    doc.check().unwrap();
    let now = Player::new(&doc).unwrap();
    for i in 0..250 {
        let t = f64::from(i) * 0.5;
        let (a, b) = (was.at(t), now.at(t));
        let (x, y) = (a.camera.unwrap(), b.camera.unwrap());
        for i in 0..3 {
            let off = (x.position[i] - y.position[i])
                .abs()
                .max((x.turn[i] - y.turn[i]).abs());
            assert!(off <= 1e-9, "the camera is off by {off} at {t}, limit 1e-9");
        }
        let (x, y) = (&a.actors[0], &b.actors[0]);
        assert_eq!(
            (x.body.len(), &x.weapon, &x.expression),
            (y.body.len(), &y.weapon, &y.expression)
        );
        assert_eq!(
            (a.lines.len(), a.sounds.len(), a.lights.len()),
            (b.lines.len(), b.sounds.len(), b.lights.len())
        );
    }
}

#[test]
fn a_clip_is_not_split_inside_its_fades() {
    let mut line = Timeline::new();
    let clip = add(&mut line, MAIN, 0, 30, point_shot("wide"));
    clip.fade_in.ticks = 10;
    let id = clip.id;
    let mut e = line.edit(MAIN).unwrap();
    assert!(e.split(id, 5).unwrap_err().contains("outside its fades"));
    assert!(e.split(id, 30).unwrap_err().contains("not at tick"));
    let second = e.split(id, 10).unwrap();
    let s = e.sequence();
    assert_eq!(
        (
            s.clip(id).unwrap().fade_in.ticks,
            s.clip(second).unwrap().fade_in.ticks
        ),
        (10, 0)
    );
}

#[test]
fn removing_with_a_ripple_closes_the_time() {
    let (mut line, _, [a, ..]) = three();
    line.edit(MAIN)
        .unwrap()
        .remove(&[a], Ripple::Tracks)
        .unwrap();
    assert_eq!(laid(&line), [row(&[("b", 10, 20)]), row(&[("c", 15, 25)])]);

    // Two clips over the same time close it once.
    let (mut line, [first, _], [a, ..]) = three();
    let mut e = line.edit(MAIN).unwrap();
    let over = e.insert(first, "over", 5, 10, call("over")).unwrap();
    e.remove(&[a, over], Ripple::All).unwrap();
    assert_eq!(laid(&line), [row(&[("b", 5, 15)]), row(&[("c", 0, 10)])]);
}

#[test]
fn cutting_and_pasting_time() {
    let (mut line, tracks, _) = three();
    line.main.length = Some(40);
    let mut e = line.edit(MAIN).unwrap();
    e.add_mark(27, 27, "beat");
    let sel = Selection {
        from: 5,
        to: 22,
        tracks: tracks.to_vec(),
    };
    let copied = e.copy(&sel).unwrap();
    let cut = e.cut(&sel, Ripple::All).unwrap();
    let spans = |b: &crate::Clipboard| {
        b.clips()
            .map(|c| (c.name.clone(), c.at, c.end(), c.from))
            .collect::<Vec<_>>()
    };
    let want = [
        ("a".to_owned(), 0, 5, 5.0),
        ("b".to_owned(), 15, 17, 0.0),
        ("c".to_owned(), 10, 17, 0.0),
    ];
    assert_eq!(spans(&cut), want);
    assert_eq!(spans(&copied), want);
    assert_eq!(
        laid(&line),
        [row(&[("a", 0, 5), ("b", 5, 13)]), row(&[("c", 5, 8)])]
    );
    assert_eq!((line.main.marks[0].from, line.main.length), (10, Some(23)));

    // Back where it was. The clips are in two halves with the same content.
    let mut e = line.edit(MAIN).unwrap();
    let pasted = e.paste(&cut, 5, None, Ripple::All).unwrap();
    assert_eq!(pasted.len(), 3);
    assert_eq!(
        laid(&line),
        [
            row(&[("a", 0, 5), ("a", 5, 10), ("b", 20, 22), ("b", 22, 30)]),
            row(&[("c", 15, 22), ("c", 22, 25)]),
        ]
    );
    assert_eq!((line.main.marks[0].from, line.main.length), (27, Some(40)));
    let halves: Vec<f64> = line.main.tracks[0].clips.iter().map(|c| c.from).collect();
    assert_eq!(halves, [0.0, 5.0, 0.0, 2.0]);
}

#[test]
fn a_paste_makes_new_ids_groups_and_title_names() {
    let mut doc = blank();
    let line = doc.timeline.as_mut().unwrap();
    let one = add(line, MAIN, 0, 10, card("one")).id;
    let shot = add(line, MAIN, 0, 10, point_shot("wide")).id;
    let tracks: Vec<u64> = line.main.tracks.iter().map(|t| t.id).collect();
    let mut e = line.edit(MAIN).unwrap();
    let group = e.group(&[one, shot]).unwrap();
    let copied = e
        .copy(&Selection {
            from: 0,
            to: 10,
            tracks,
        })
        .unwrap();
    let first = e.paste(&copied, 10, None, Ripple::Off).unwrap();
    let second = e.paste(&copied, 20, None, Ripple::Off).unwrap();
    let s = e.sequence();
    let groups = |ids: &[u64]| {
        ids.iter()
            .map(|id| s.clip(*id).unwrap().group)
            .collect::<Vec<_>>()
    };
    assert_eq!(groups(&first)[0], groups(&first)[1]);
    assert_ne!(groups(&first)[0], groups(&second)[0]);
    assert_ne!(groups(&first)[0], Some(group));
    let titles: Vec<_> = s.tracks[0]
        .clips
        .iter()
        .map(|c| {
            if let What::Title(t) = &c.what {
                t.title.clone()
            } else {
                String::new()
            }
        })
        .collect();
    assert_eq!(titles, ["one", "one_2", "one_3"]);
    doc.check().unwrap();
}

#[test]
fn a_paste_with_no_track_to_go_on_changes_nothing() {
    let (mut line, [first, _], _) = three();
    let sel = Selection {
        from: 0,
        to: 10,
        tracks: vec![first],
    };
    let copied = line.edit(MAIN).unwrap().copy(&sel).unwrap();
    line.sequences.insert("inner".into(), Sequence::default());
    let was = line.clone();
    let said = line
        .edit("inner")
        .unwrap()
        .paste(&copied, 0, None, Ripple::Off)
        .unwrap_err();
    assert!(said.contains("no Script track"), "{said}");
    assert_eq!(line, was);
}

#[test]
fn a_group_moves_together_until_it_is_let_go() {
    let (mut line, _, [a, _, c]) = three();
    let mut e = line.edit(MAIN).unwrap();
    e.group(&[a, c]).unwrap();
    e.move_clips(&[a], 3, None, Ripple::Off).unwrap();
    assert_eq!(e.sequence().clip(c).unwrap().at, 18);
    e.ungroup(&[c]).unwrap();
    e.move_clips(&[a], 3, None, Ripple::Off).unwrap();
    assert_eq!(
        (
            e.sequence().clip(a).unwrap().at,
            e.sequence().clip(c).unwrap().at
        ),
        (6, 18)
    );
}

#[test]
fn a_locked_track_stays_as_it_is() {
    let (mut line, [first, second], [a, _, c]) = three();
    line.main.track_mut(second).unwrap().lock = true;
    let mut e = line.edit(MAIN).unwrap();
    assert!(
        e.move_clips(&[c], 1, None, Ripple::Off)
            .unwrap_err()
            .contains("locked")
    );
    assert!(e.remove_track(second).unwrap_err().contains("locked"));
    assert!(e.split(c, 18).unwrap_err().contains("locked"));
    e.move_clips(&[a], 10, None, Ripple::All).unwrap();
    assert_eq!(
        laid(&line),
        [row(&[("a", 10, 20), ("b", 30, 40)]), row(&[("c", 15, 25)])]
    );
    // A group with one locked clip doesn't come apart.
    line.main.track_mut(second).unwrap().lock = false;
    line.edit(MAIN).unwrap().group(&[a, c]).unwrap();
    line.main.track_mut(first).unwrap().lock = true;
    assert!(
        line.edit(MAIN)
            .unwrap()
            .move_clips(&[c], 1, None, Ripple::Off)
            .is_err()
    );
}

#[test]
fn slower_slipped_and_crossfaded() {
    let (mut line, _, [a, b, _]) = three();
    let mut e = line.edit(MAIN).unwrap();
    e.set_speed(a, 0.5, Ripple::Tracks).unwrap();
    let clip = e.sequence().clip(a).unwrap();
    assert_eq!((clip.len, clip.content(20.0)), (20, 10.0));
    assert_eq!(e.sequence().clip(b).unwrap().at, 30);
    e.slip(a, 3.0).unwrap();
    assert_eq!(e.sequence().clip(a).unwrap().content(0.0), 3.0);
    assert!(e.set_speed(a, 0.0, Ripple::Off).is_err());

    let mut line = Timeline::new();
    let left = add(&mut line, MAIN, 0, 30, card("left")).id;
    let track = line.main.tracks[0].id;
    let mut e = line.edit(MAIN).unwrap();
    let right = e.insert(track, "right", 20, 30, card("right")).unwrap();
    assert_eq!(e.crossfade(left, right), Ok(10));
    let s = e.sequence();
    assert_eq!(
        (
            s.clip(left).unwrap().fade_out.ticks,
            s.clip(right).unwrap().fade_in.ticks
        ),
        (10, 10)
    );
    assert!(e.crossfade(right, left).is_err());
}

#[test]
fn a_gap_closes() {
    let (mut line, [first, _], _) = three();
    let mut e = line.edit(MAIN).unwrap();
    assert!(e.close_gap(first, 5, Ripple::Off).is_err());
    assert_eq!(e.close_gap(first, 12, Ripple::Off), Ok(10));
    assert!(e.close_gap(first, 50, Ripple::Off).is_err());
    assert_eq!(
        laid(&line),
        [row(&[("a", 0, 10), ("b", 10, 20)]), row(&[("c", 15, 25)])]
    );
}

#[test]
fn tracks_go_in_and_out_of_folders() {
    let mut line = Timeline::new();
    let mut e = line.edit(MAIN).unwrap();
    let chief = e.add_track("Chief", Kind::Folder, None).unwrap();
    let music = e.add_track("Music", Kind::Sound, None).unwrap();
    let body = e.add_track("Body", Kind::Body, Some(chief)).unwrap();
    let face = e.add_track("Face", Kind::Face, Some(chief)).unwrap();
    let order = |e: &crate::Edit<'_>| e.sequence().tracks.iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(order(&e), [chief, body, face, music]);
    e.move_track(face, Some(chief), Some(body)).unwrap();
    assert_eq!(order(&e), [chief, face, body, music]);
    e.move_track(chief, None, None).unwrap();
    assert_eq!(order(&e), [music, chief, face, body]);
    e.move_track(music, Some(chief), None).unwrap();
    assert_eq!(order(&e), [chief, face, body, music]);
    assert!(e.move_track(chief, Some(chief), None).is_err());
    assert!(
        e.add_track("x", Kind::Body, Some(body))
            .unwrap_err()
            .contains("not a folder")
    );
    assert_eq!(e.remove_track(chief).unwrap().len(), 4);
    assert!(e.sequence().tracks.is_empty());
}

#[test]
fn drags_land_on_clips_keys_marks_and_the_grid() {
    let mut line = Timeline::new();
    let (from, to) = ([0.0; 3], [1.0, 0.0, 0.0]);
    let shot = What::Camera(Camera::new(Stand::Path(travel(from, to, 40.0))));
    let id = add(&mut line, MAIN, 10, 90, shot).id;
    line.edit(MAIN).unwrap().add_mark(63, 63, "beat");
    let s = &line.main;
    let snap = Snap {
        every: 15,
        clips: true,
        keys: true,
        marks: true,
        reach: 3,
    };
    // The clip's start, the key at content 40, the mark, then the grid.
    assert_eq!(
        [12, 48, 61, 80].map(|t| snap.at(s, t, &[])),
        [10, 50, 63, 75]
    );
    assert_eq!(snap.at(s, 11, &[id]), 15, "a clip isn't pulled to itself");
    // By its end, which is nearer to the mark.
    let marks = Snap {
        marks: true,
        reach: 3,
        ..Snap::default()
    };
    assert_eq!(marks.clip(s, 41, 20, &[]), 43);
    assert_eq!(marks.clip(s, 30, 20, &[]), 30);
}

#[test]
fn a_drag_is_one_step_and_a_bad_edit_is_none() {
    let mut history = History::new(every_kind());
    let was = history.doc().clone();
    let id = was.timeline.as_ref().unwrap().main.tracks[1].clips[0].id;
    for _ in 0..5 {
        history
            .amend_timeline("Move", |l| {
                l.edit(MAIN)?.move_clips(&[id], 1, None, Ripple::Off)
            })
            .unwrap();
    }
    assert_eq!(history.steps().collect::<Vec<_>>(), ["Move"]);
    let bad = history.edit_timeline("Break", |l| {
        l.main.tracks[0].clips[0].len = 0;
        Ok(())
    });
    assert!(bad.is_err());
    history.edit_timeline("Nothing", |_| Ok(())).unwrap();
    assert_eq!(history.steps().count(), 1);
    assert_eq!(history.undo(), Some("Move"));
    assert_eq!(history.doc(), &was);
    assert_eq!(history.redo(), Some("Move"));
    let line = history.doc().timeline.as_ref().unwrap();
    assert_eq!(line.main.clip(id).unwrap().at, 65);
}
