//! The document over invented sources (no game data).
use super::*;
use crate::envelope::Shape;
use crate::fx::{Effect, SourceRange};
use crate::{Pool, Wave};

fn wave(frames: usize) -> Wave {
    Wave {
        channels: 1,
        rate: 8_000,
        pcm: (0..frames).map(|i| (i % 1000) as i16).collect(),
    }
}

/// Two tracks; a 100 frame clip at 100 on the first and one at 300 on the
/// second.
fn setup() -> (Project, [u64; 2], [u64; 2]) {
    let mut p = Project::new(8_000);
    Pool::new()
        .add(&mut p, "a", "a.wav", &wave(100), &[])
        .unwrap();
    let tracks = [p.add_track("one"), p.add_track("two")];
    let clips = [
        p.insert_clip(tracks[0], "a", 100).unwrap(),
        p.insert_clip(tracks[1], "a", 300).unwrap(),
    ];
    (p, tracks, clips)
}

/// Each clip of a row as (at, from, len).
fn row(p: &Project, row: usize) -> Vec<(u64, u64, u64)> {
    p.tracks[row]
        .clips
        .iter()
        .map(|c| (c.at, c.from, c.len))
        .collect()
}

fn select(tracks: &[u64], from: u64, to: u64) -> Selection {
    Selection {
        from,
        to,
        tracks: tracks.to_vec(),
    }
}

#[test]
fn a_document_is_text_and_back() {
    let (mut p, tracks, clips) = setup();
    let clip = p.clip_mut(clips[0]).unwrap();
    clip.fade_in = Fade::new(10, Shape::Smooth);
    clip.volume.set(5, -3.0);
    clip.effects.insert(Effect::Reverse, None).unwrap();
    p.track_mut(tracks[1]).unwrap().pan = -0.5;
    p.add_marker(40, "here");
    p.loop_points = Some(Loop { from: 10, to: 90 });
    let text = p.to_yaml();
    assert_eq!(Project::from_yaml(&text).unwrap(), p, "{text}");
    assert!(Project::from_yaml(&text.replace("rate: 8000", "rate: 0")).is_err());
    assert!(Project::from_yaml(&text.replace("source: a", "source: b")).is_err());
}

#[test]
fn a_sound_opens_as_one_clip_through_its_edits() {
    let edits = [Edit::Trim {
        start_ms: 1.0,
        end_ms: None,
    }];
    let (p, pool) = Project::from_sound("sounds/a.wav", &wave(100), &edits).unwrap();
    assert_eq!(row(&p, 0), [(0, 0, 92)]);
    pool.check(&p).unwrap();
}

#[test]
fn a_split_plays_on_from_the_first_part() {
    let (mut p, _, clips) = setup();
    let c = p.clip_mut(clips[0]).unwrap();
    c.fade_in = Fade::new(10, Shape::Linear);
    c.fade_out = Fade::new(20, Shape::Linear);
    let right = p.split(clips[0], 130).unwrap();
    assert_eq!(row(&p, 0), [(100, 0, 30), (130, 30, 70)]);
    let (l, r) = (p.clip(clips[0]).unwrap(), p.clip(right).unwrap());
    assert_eq!(
        (l.fade_in.len, l.fade_out.len, r.fade_in.len, r.fade_out.len),
        (10, 0, 0, 20)
    );
    assert!(p.split(clips[0], 100).is_err() && p.split(clips[0], 130).is_err());
    p.check().unwrap();
}

#[test]
fn a_split_of_a_faster_or_reversed_clip_takes_the_source_it_played() {
    let (mut p, _, clips) = setup();
    p.clip_mut(clips[0]).unwrap().effects =
        vec![Effect::Speed { factor: 2.0 }, Effect::Reverse].into();
    assert_eq!(p.clip(clips[0]).unwrap().frames(), 50);
    p.split(clips[0], 110).unwrap();
    // Backwards: the first part plays the end of the source.
    assert_eq!(row(&p, 0), [(100, 80, 20), (110, 0, 80)]);
    assert_eq!(p.end(), 400);
}

#[test]
fn a_cut_leaves_a_gap_or_closes_it() {
    let (p, tracks, _) = setup();
    let sel = select(&tracks[..1], 120, 150);
    let mut q = p.clone();
    let taken = q.cut(&sel, Ripple::Off).unwrap();
    assert_eq!(row(&q, 0), [(100, 0, 20), (150, 50, 50)]);
    assert_eq!((taken.frames(), taken.rows().len()), (30, 1));
    assert_eq!((taken.rows()[0][0].at, taken.rows()[0][0].from), (0, 20));

    let mut q = p.clone();
    q.add_marker(400, "end");
    q.cut(&sel, Ripple::Tracks).unwrap();
    assert_eq!(
        (row(&q, 0), row(&q, 1)),
        (vec![(100, 0, 20), (120, 50, 50)], vec![(300, 0, 100)])
    );
    assert_eq!(q.marks[0].from, 400);
    q.check().unwrap();

    let mut q = p.clone();
    q.add_marker(400, "end");
    q.add_label(110, 130, "in it");
    q.loop_points = Some(Loop { from: 125, to: 145 });
    q.cut(&sel, Ripple::All).unwrap();
    assert_eq!(row(&q, 1), [(270, 0, 100)]);
    let marks: Vec<_> = q.marks.iter().map(|m| (m.from, m.to)).collect();
    assert_eq!(marks, [(110, 120), (370, 370)]);
    // A loop that was all inside the cut is gone.
    assert_eq!(q.loop_points, None);
}

#[test]
fn what_is_marked_goes_with_the_only_track_that_has_a_sound() {
    let (mut p, tracks, _) = setup();
    p.loop_points = Some(Loop { from: 160, to: 190 });
    let sel = select(&tracks[..1], 120, 150);
    // The other track stays where it is, and the mark with it.
    let mut q = p.clone();
    q.cut(&sel, Ripple::Tracks).unwrap();
    assert_eq!(q.loop_points, Some(Loop { from: 160, to: 190 }));
    p.track_mut(tracks[1]).unwrap().clips.clear();
    let mut q = p.clone();
    let taken = q.cut(&sel, Ripple::Tracks).unwrap();
    assert_eq!(q.loop_points, Some(Loop { from: 130, to: 160 }));
    q.paste(&taken, 120, Some(tracks[0]), Ripple::Tracks)
        .unwrap();
    assert_eq!(q.loop_points, p.loop_points);
    p.cut(&sel, Ripple::Off).unwrap();
    assert_eq!(p.loop_points, Some(Loop { from: 160, to: 190 }));
}

#[test]
fn a_copy_changes_nothing() {
    let (p, tracks, _) = setup();
    let before = p.clone();
    let taken = p.copy(&select(&tracks, 0, 1000)).unwrap();
    assert_eq!(p, before);
    assert_eq!(
        taken.rows().iter().map(Vec::len).collect::<Vec<_>>(),
        [1, 1]
    );
    assert_eq!(taken.sources().collect::<Vec<_>>(), ["a"]);
    assert!(p.copy(&select(&tracks, 5, 5)).is_err());
    assert!(p.copy(&select(&[99], 0, 5)).is_err());
    assert!(p.copy(&select(&[], 0, 5)).is_err());
}

#[test]
fn a_paste_lays_over_or_makes_room() {
    let (p, tracks, _) = setup();
    let taken = p.copy(&select(&tracks[..1], 90, 120)).unwrap();
    let mut q = p.clone();
    let ids = q.paste(&taken, 140, None, Ripple::Off).unwrap();
    assert_eq!(row(&q, 0), [(100, 0, 100), (150, 0, 20)]);
    assert_eq!(q.clip(ids[0]).unwrap().at, 150);

    let mut q = p.clone();
    q.paste(&taken, 140, Some(tracks[0]), Ripple::Tracks)
        .unwrap();
    assert_eq!(row(&q, 0), [(100, 0, 40), (150, 0, 20), (170, 40, 60)]);
    q.check().unwrap();
}

#[test]
fn a_paste_makes_the_tracks_and_brings_the_sources_it_needs() {
    let (p, tracks, _) = setup();
    let taken = p.copy(&select(&tracks, 100, 400)).unwrap();
    let mut other = Project::new(8_000);
    other.paste(&taken, 0, None, Ripple::Off).unwrap();
    assert_eq!(
        (row(&other, 0), row(&other, 1)),
        (vec![(0, 0, 100)], vec![(200, 0, 100)])
    );
    other.check().unwrap();
    assert!(
        Project::new(16_000)
            .paste(&taken, 0, None, Ripple::Off)
            .is_err()
    );
    let mut other = Project::new(8_000);
    Pool::new()
        .add(&mut other, "a", "else.wav", &wave(50), &[])
        .unwrap();
    assert!(other.paste(&taken, 0, None, Ripple::Off).is_err());
    assert!(other.tracks.is_empty());
}

#[test]
fn trimming_to_a_selection_keeps_only_that() {
    let (mut p, tracks, _) = setup();
    p.trim_to(&select(&tracks[..1], 120, 150)).unwrap();
    assert_eq!(
        (row(&p, 0), row(&p, 1)),
        (vec![(120, 20, 30)], vec![(300, 0, 100)])
    );
}

#[test]
fn an_edge_drags_in_and_back_out_to_the_end_of_the_source() {
    let (mut p, _, clips) = setup();
    p.clip_mut(clips[0]).unwrap().fade_in = Fade::new(5, Shape::Linear);
    assert_eq!(p.trim(clips[0], Edge::Start, 130, Ripple::Off), Ok(130));
    assert_eq!(p.trim(clips[0], Edge::End, 180, Ripple::Off), Ok(180));
    assert_eq!(row(&p, 0), [(130, 30, 50)]);
    assert_eq!(p.clip(clips[0]).unwrap().fade_in.len, 5);
    // Further out than there is sound.
    assert_eq!(p.trim(clips[0], Edge::Start, 0, Ripple::Off), Ok(100));
    assert_eq!(p.trim(clips[0], Edge::End, 900, Ripple::Off), Ok(200));
    assert_eq!(row(&p, 0), [(100, 0, 100)]);
    assert!(p.trim(clips[0], Edge::Start, 200, Ripple::Off).is_err());
    assert!(p.trim(clips[0], Edge::End, 100, Ripple::Off).is_err());
}

#[test]
fn an_edge_dragged_with_a_ripple_takes_the_rest_along() {
    let (mut p, tracks, clips) = setup();
    p.insert_clip(tracks[0], "a", 200).unwrap();
    assert_eq!(p.trim(clips[0], Edge::Start, 130, Ripple::Tracks), Ok(100));
    assert_eq!(row(&p, 0), [(100, 30, 70), (170, 0, 100)]);
    assert_eq!(p.trim(clips[0], Edge::End, 160, Ripple::Tracks), Ok(160));
    assert_eq!(row(&p, 0), [(100, 30, 60), (160, 0, 100)]);
    assert_eq!(p.trim(clips[0], Edge::Start, 90, Ripple::Tracks), Ok(100));
    assert_eq!(row(&p, 0), [(100, 20, 70), (170, 0, 100)]);
    assert_eq!(p.trim(clips[0], Edge::End, 180, Ripple::Tracks), Ok(180));
    assert_eq!(row(&p, 0), [(100, 20, 80), (180, 0, 100)]);
}

#[test]
fn a_reversed_clip_is_drawn_out_from_the_other_end_of_the_source() {
    let (mut p, _, clips) = setup();
    p.clip_mut(clips[0]).unwrap().effects = vec![Effect::Reverse].into();
    p.trim(clips[0], Edge::Start, 130, Ripple::Off).unwrap();
    assert_eq!(row(&p, 0), [(130, 0, 70)]);
    p.trim(clips[0], Edge::End, 180, Ripple::Off).unwrap();
    assert_eq!(row(&p, 0), [(130, 20, 50)]);
    p.trim(clips[0], Edge::Start, 120, Ripple::Off).unwrap();
    p.trim(clips[0], Edge::End, 190, Ripple::Off).unwrap();
    assert_eq!(row(&p, 0), [(120, 10, 70)]);
}

#[test]
fn clips_move_together_and_stop_at_the_start() {
    let (mut p, _, clips) = setup();
    assert_eq!(p.move_clips(&clips, -150, 0, Ripple::Off), Ok(-100));
    assert_eq!((row(&p, 0)[0].0, row(&p, 1)[0].0), (0, 200));
    assert!(p.move_clips(&clips, 0, 1, Ripple::Off).is_err());
    p.move_clips(&clips[..1], 10, 1, Ripple::Off).unwrap();
    assert_eq!((row(&p, 0).len(), row(&p, 1)[0].0), (0, 10));
    assert!(p.move_clips(&[], 1, 0, Ripple::Off).is_err());
    assert!(p.move_clips(&clips, 1, 1, Ripple::All).is_err());
}

#[test]
fn a_move_with_a_ripple_takes_what_is_later() {
    let (mut p, tracks, clips) = setup();
    p.insert_clip(tracks[0], "a", 500).unwrap();
    p.move_clips(&clips[..1], 20, 0, Ripple::Tracks).unwrap();
    assert_eq!(
        (row(&p, 0)[0].0, row(&p, 0)[1].0, row(&p, 1)[0].0),
        (120, 520, 300)
    );
    p.move_clips(&clips[..1], -50, 0, Ripple::All).unwrap();
    assert_eq!(
        (row(&p, 0)[0].0, row(&p, 0)[1].0, row(&p, 1)[0].0),
        (70, 470, 250)
    );
}

#[test]
fn clips_that_overlap_or_meet_crossfade() {
    let (mut p, _, clips) = setup();
    let right = p.split(clips[0], 150).unwrap();
    assert_eq!(p.crossfade(clips[0], right, 20, Shape::Slow), Ok(20));
    assert_eq!(row(&p, 0), [(100, 0, 60), (140, 40, 60)]);
    assert_eq!(
        p.clip(clips[0]).unwrap().fade_out,
        Fade::new(20, Shape::Fast)
    );
    assert_eq!(p.clip(right).unwrap().fade_in, Fade::new(20, Shape::Slow));
    // They overlap already: that is the crossfade.
    p.move_clips(&[right], -10, 0, Ripple::Off).unwrap();
    assert_eq!(p.crossfade(clips[0], right, 5, Shape::Linear), Ok(30));

    p.move_clips(&[right], 100, 0, Ripple::Off).unwrap();
    let before = p.clone();
    assert!(
        p.crossfade(clips[0], right, 20, Shape::Linear)
            .unwrap_err()
            .contains("gap")
    );
    assert!(p.crossfade(right, clips[0], 20, Shape::Linear).is_err());
    assert!(p.crossfade(clips[0], clips[1], 20, Shape::Linear).is_err());
    assert_eq!(p, before);
}

#[test]
fn whole_clips_that_meet_have_nothing_to_crossfade_with() {
    let (mut p, tracks, clips) = setup();
    let next = p.insert_clip(tracks[0], "a", 200).unwrap();
    assert!(
        p.crossfade(clips[0], next, 20, Shape::Linear)
            .unwrap_err()
            .contains("past the join")
    );
}

#[test]
fn a_volume_line_moves_with_its_part() {
    let (mut p, _, clips) = setup();
    let c = p.clip_mut(clips[0]).unwrap();
    c.volume.set(0, 0.0);
    c.volume.set(100, -10.0);
    let right = p.split(clips[0], 150).unwrap();
    assert_eq!(p.clip(right).unwrap().volume.db_at(0), -5.0);
    // Drawn out again, the line stays over the sound it was drawn on.
    p.trim(right, Edge::Start, 130, Ripple::Off).unwrap();
    assert_eq!(p.clip(right).unwrap().volume.db_at(20), -5.0);
}

#[test]
fn gains_are_the_clips_level_line_and_fades() {
    let (mut p, _, clips) = setup();
    let c = p.clip_mut(clips[0]).unwrap();
    c.gain_db = 20.0;
    c.fade_out = Fade::new(50, Shape::Linear);
    let mut g = [0.0; 4];
    c.gains(48, &mut g);
    assert_eq!([g[0], g[1]], [10.0, 10.0]);
    assert!((g[2] - 9.9).abs() < 1e-9 && (g[3] - 9.7).abs() < 1e-9);
    c.gains(99, &mut g);
    // Its tail is silent: it was faded out.
    assert!((g[0] - 0.1).abs() < 1e-9 && g[1..] == [0.0; 3]);
}

#[test]
fn mute_and_solo_say_what_is_heard() {
    let (mut p, tracks, _) = setup();
    let heard = |p: &Project| p.tracks.iter().map(|t| p.audible(t)).collect::<Vec<_>>();
    assert_eq!(heard(&p), [true, true]);
    p.track_mut(tracks[0]).unwrap().solo = true;
    assert_eq!(heard(&p), [true, false]);
    p.track_mut(tracks[0]).unwrap().mute = true;
    assert_eq!(heard(&p), [false, false]);
}

#[test]
fn a_drag_snaps_to_edges_and_marks_then_to_the_grid() {
    let (mut p, _, clips) = setup();
    p.add_marker(245, "m");
    let mut snap = Snap {
        grid: Grid::Off,
        clips: true,
        marks: true,
        reach: 6,
    };
    assert_eq!(snap.at(&p, 104, &[]), 100);
    assert_eq!(snap.at(&p, 104, &clips), 104);
    assert_eq!(snap.at(&p, 250, &[]), 245);
    assert_eq!(snap.at(&p, 252, &[]), 252);
    snap.grid = Grid::Every { frames: 40 };
    assert_eq!(
        (
            snap.at(&p, 104, &[]),
            snap.at(&p, 252, &[]),
            snap.at(&p, 262, &[])
        ),
        (100, 240, 280)
    );
    // 120 beats a minute at 8 kHz is 4000 frames a beat.
    snap.grid = Grid::Beats {
        bpm: 120.0,
        first: 500,
        per_beat: 4,
    };
    assert_eq!((snap.at(&p, 3700, &[]), snap.at(&p, 0, &[])), (3500, 500));
}

#[test]
fn a_dragged_clip_lands_by_its_nearer_end() {
    let (p, _, clips) = setup();
    let snap = Snap {
        grid: Grid::Off,
        clips: true,
        marks: false,
        reach: 10,
    };
    // Its end meets the other clip's start at 300; its start is near none.
    assert_eq!(snap.clip(&p, 197, 100, &clips[..1]), 200);
    assert_eq!(snap.clip(&p, 200, 100, &clips[..1]), 200);
    assert_eq!(snap.clip(&p, 250, 100, &clips[..1]), 250);
}

#[test]
fn undo_and_redo_walk_the_steps_and_a_drag_is_one() {
    let (p, tracks, clips) = setup();
    let mut h = History::new(p.clone());
    h.edit("Split", |p| p.split(clips[0], 150)).unwrap();
    for pan in [0.1, 0.2, 0.3] {
        h.amend("Pan", |p| {
            p.track_mut(tracks[0])?.pan = pan;
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(h.steps().collect::<Vec<_>>(), ["Split", "Pan"]);
    let last = h.project().clone();
    assert_eq!(h.undo(), Some("Pan"));
    assert_eq!(h.project().tracks[0].pan, 0.0);
    assert_eq!(h.undo(), Some("Split"));
    assert_eq!(h.project(), &p);
    assert_eq!(h.undo(), None);
    assert_eq!(
        (h.redo().map(str::to_owned), h.redo().map(str::to_owned)),
        (Some("Split".into()), Some("Pan".into()))
    );
    assert_eq!(h.project(), &last);
}

#[test]
fn an_edit_that_cannot_be_played_changes_nothing() {
    let (p, tracks, _) = setup();
    let mut h = History::new(p.clone());
    let r = h.edit("Pan", |p| {
        p.track_mut(tracks[0])?.pan = 2.0;
        Ok(())
    });
    assert!(r.unwrap_err().contains("pan 2"));
    h.edit("Nothing", |_| Ok(())).unwrap();
    assert_eq!((h.project(), h.steps().count()), (&p, 0));
}

#[test]
fn what_noise_is_learned_from_must_be_there_and_is_kept() {
    let (mut p, _, clips) = setup();
    Pool::new()
        .add(&mut p, "room", "room.wav", &wave(3000), &[])
        .unwrap();
    assert_eq!(p.clone().drop_unused_sources(), 1);
    let removal = |from| Effect::NoiseRemoval {
        sample: SourceRange {
            source: "room".into(),
            from,
            len: 2000,
        },
        reduce_db: 12.0,
        sensitivity_db: 6.0,
        smooth_bins: 3,
    };
    p.clip_mut(clips[0]).unwrap().effects = vec![removal(1000)].into();
    p.check().unwrap();
    assert_eq!(p.drop_unused_sources(), 0);
    let taken = p
        .copy(&Selection {
            from: 0,
            to: 200,
            tracks: vec![p.tracks[0].id],
        })
        .unwrap();
    assert_eq!(taken.sources().collect::<Vec<_>>(), ["a", "room"]);
    p.effects = vec![removal(1001)].into();
    assert!(p.check().unwrap_err().contains("room"));
}
