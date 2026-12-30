//! Edits of a stretch and of clips, over an invented source.
use super::*;
use crate::{Looping, Pool, Target, Wave, When};

/// One track with one clip of 1000 frames at 0, its source 1000 long.
fn one() -> (Project, u64, u64) {
    let mut p = Project::new(8_000);
    let wave = Wave { channels: 1, rate: 8_000, pcm: vec![1000; 1000] };
    Pool::new().add(&mut p, "a", "a.wav", &wave, &[]).unwrap();
    let track = p.add_track("one");
    let clip = p.insert_clip(track, "a", 0).unwrap();
    (p, track, clip)
}

fn part(track: u64, from: u64, to: u64) -> On {
    On::Range(Selection { from, to, tracks: vec![track] })
}

/// Each clip as its start and its end.
fn places(p: &Project) -> Vec<(u64, u64)> {
    p.tracks[0].clips.iter().map(|c| (c.at, c.end())).collect()
}

#[test]
fn a_change_of_a_stretch_leaves_the_rest_as_it_was() {
    let (mut p, track, clip) = one();
    let ids = p.change(&part(track, 200, 500), Change::Volume { db: -6.0 }).unwrap();
    assert_eq!(places(&p), [(0, 200), (200, 500), (500, 1000)]);
    assert_eq!(ids.len(), 1);
    let gains: Vec<f64> = p.tracks[0].clips.iter().map(|c| c.gain_db).collect();
    assert_eq!(gains, [0.0, -6.0, 0.0]);
    assert_eq!(p.clip(clip).unwrap().at, 0, "the first part keeps its number");
    p.check().unwrap();
    // The same stretch again changes the same clip.
    assert_eq!(p.change(&part(track, 200, 500), Change::Volume { db: -6.0 }).unwrap(), ids);
    assert_eq!(p.clip(ids[0]).unwrap().gain_db, -12.0);
}

#[test]
fn a_stretch_with_no_sound_is_refused_and_so_is_a_setting_outside_its_limits() {
    let (mut p, track, clip) = one();
    assert_eq!(p.change(&part(track, 2000, 3000), Change::Reverse).unwrap_err(), "there is no sound there");
    assert!(p.change(&On::Clips(vec![clip]), Change::Stretch { percent: 10.0 }).unwrap_err().starts_with("percent 10"));
    assert!(p.change(&On::Clips(vec![99]), Change::Reverse).is_err());
}

#[test]
fn a_fade_over_one_clip_is_its_fade_and_over_two_is_one_line() {
    let (mut p, track, _) = one();
    p.change(&part(track, 600, 1000), Change::FadeOut { shape: Shape::Linear }).unwrap();
    let last = p.tracks[0].clips.last().unwrap();
    assert_eq!((last.fade_out.len, last.volume.is_empty()), (400, true));
    p.change(&part(track, 0, 600), Change::FadeIn { shape: Shape::Linear }).unwrap();
    assert_eq!(places(&p), [(0, 1000)], "a fade at an end cuts nothing");
    assert_eq!(p.tracks[0].clips[0].fade_in.len, 600);
    // One that would run into the other is on a piece of its own.
    p.change(&part(track, 0, 700), Change::FadeIn { shape: Shape::Linear }).unwrap();
    assert_eq!(places(&p), [(0, 700), (700, 1000)]);

    let (mut p, track, clip) = one();
    p.split(clip, 500).unwrap();
    p.change(&part(track, 0, 1000), Change::FadeIn { shape: Shape::Linear }).unwrap();
    let gain = |p: &Project, n: usize, at: u64| {
        let mut g = [1.0];
        p.tracks[0].clips[n].gains(at, &mut g);
        g[0]
    };
    // Half way it is half as loud, on both sides of the join.
    assert!((gain(&p, 0, 499) - 0.5).abs() < 0.02, "{}", gain(&p, 0, 499));
    assert!((gain(&p, 1, 0) - 0.5).abs() < 0.02, "{}", gain(&p, 1, 0));
    assert!(gain(&p, 0, 0) < 0.001);
    assert!((gain(&p, 1, 499) - 1.0).abs() < 0.02);
}

#[test]
fn a_stretch_that_grows_moves_what_is_after_it() {
    let (mut p, track, _) = one();
    let ids = p.change(&part(track, 200, 400), Change::Stretch { percent: 200.0 }).unwrap();
    assert_eq!(places(&p), [(0, 200), (200, 600), (600, 1200)]);
    // Back to where it was, with no effect left on it.
    p.change(&On::Clips(ids.clone()), Change::Stretch { percent: 50.0 }).unwrap();
    assert_eq!(places(&p), [(0, 200), (200, 400), (400, 1000)]);
    assert!(p.clip(ids[0]).unwrap().effects.is_empty());
}

#[test]
fn pitch_adds_up_and_goes_at_nothing() {
    let (mut p, _, clip) = one();
    let on = On::Clips(vec![clip]);
    p.change(&on, Change::Pitch { semitones: 3.0 }).unwrap();
    p.change(&on, Change::Pitch { semitones: 2.0 }).unwrap();
    let effects = |p: &Project| p.clip(clip).unwrap().effects.slots.iter().map(|s| s.effect.clone()).collect::<Vec<_>>();
    assert_eq!(effects(&p), [Effect::Pitch { semitones: 5.0 }]);
    p.change(&on, Change::Pitch { semitones: -5.0 }).unwrap();
    assert!(effects(&p).is_empty());
    p.change(&on, Change::Level { dbfs: -1.0 }).unwrap();
    p.change(&on, Change::Level { dbfs: -3.0 }).unwrap();
    assert_eq!(effects(&p), [Effect::NormalisePeak { dbfs: -3.0 }]);
}

#[test]
fn a_stretch_is_reversed_as_a_whole_and_twice_is_as_it_was() {
    let (mut p, track, clip) = one();
    p.split(clip, 300).unwrap();
    p.clip_mut(clip).unwrap().fade_in = Fade::new(50, Shape::Linear);
    let before: Vec<(u64, u64)> = p.tracks[0].clips.iter().map(|c| (c.id, c.at)).collect();
    let on = part(track, 0, 1000);
    p.change(&on, Change::Reverse).unwrap();
    // The first part is now the last, and its fade is at its end.
    assert_eq!(places(&p), [(0, 700), (700, 1000)]);
    let first = p.clip(clip).unwrap();
    assert_eq!((first.at, first.fade_out.len, first.effects.reversed()), (700, 50, true));
    p.change(&on, Change::Reverse).unwrap();
    assert_eq!(p.tracks[0].clips.iter().map(|c| (c.id, c.at)).collect::<Vec<_>>(), before);
    assert!(p.clip(clip).unwrap().effects.is_empty());
}

#[test]
fn clips_are_taken_out_with_their_time_or_without() {
    let (mut p, _, clip) = one();
    let second = p.split(clip, 300).unwrap();
    let third = p.split(second, 600).unwrap();
    let mut gap = p.clone();
    gap.take_out(&On::Clips(vec![second]), Ripple::Off).unwrap();
    assert_eq!(places(&gap), [(0, 300), (600, 1000)]);
    p.take_out(&On::Clips(vec![second]), Ripple::Tracks).unwrap();
    assert_eq!(places(&p), [(0, 300), (300, 700)]);
    assert!(p.clip(third).is_ok());
}

#[test]
fn only_the_picked_clips_are_copied() {
    let (mut p, track, clip) = one();
    let second = p.split(clip, 300).unwrap();
    let third = p.split(second, 600).unwrap();
    let kept = p.copy_on(&On::Clips(vec![clip, third])).unwrap();
    assert_eq!((kept.frames(), kept.rows()[0].len()), (1000, 2));
    let ids = p.paste(&kept, 1000, Some(track), Ripple::Off).unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(places(&p)[3..], [(1000, 1300), (1600, 2000)]);
}

#[test]
fn two_clips_that_meet_turn_into_one_another() {
    // A split clip has its own sound past the join.
    let (mut p, _, clip) = one();
    let second = p.split(clip, 500).unwrap();
    let both = On::Clips(vec![clip, second]);
    assert_eq!(p.fade_across(&both, 100, Shape::Linear).unwrap(), 1);
    assert_eq!(places(&p), [(0, 550), (450, 1000)]);
    assert_eq!((p.clip(clip).unwrap().fade_out.len, p.clip(second).unwrap().fade_in.len), (100, 100));

    // Two whole files have none: the second moves over the first.
    let (mut p, track, clip) = one();
    let second = p.insert_clip(track, "a", 1000).unwrap();
    let both = On::Clips(vec![clip, second]);
    p.fade_across(&both, 100, Shape::Linear).unwrap();
    assert_eq!(places(&p), [(0, 1000), (900, 1900)]);
    assert_eq!(p.clip(second).unwrap().fade_in.len, 100);
    // And two apart do not meet.
    p.clip_mut(second).unwrap().at = 3000;
    assert_eq!(p.fade_across(&both, 100, Shape::Linear).unwrap_err(), "no two clips meet there");
}

#[test]
fn a_target_is_saved_with_the_document_and_checked() {
    let (mut p, ..) = one();
    let mut target = Target::new(r"sound\weapons\boing");
    target.permutation = 2;
    target.distance = Some([2.0, 30.0]);
    target.pitch_cents = Some([-100, 100]);
    p.target = Some(target);
    p.check().unwrap();
    assert_eq!(Project::from_yaml(&p.to_yaml()).unwrap(), p);
    let with = |f: fn(&mut Target)| {
        let mut next = p.clone();
        f(next.target.as_mut().unwrap());
        next.check().is_err()
    };
    assert!(with(|t| t.distance = Some([30.0, 2.0])));
    assert!(with(|t| t.pitch_cents = Some([100, -100])));
    assert!(with(|t| t.tag = "snd!:a".into()));
    assert!(with(|t| t.tag = r"..\a".into()));
    // How often it is heard, and when, are a detail's to say.
    assert!(with(|t| t.every = Some([1.0, 2.0])));
    let detail = Target { every: Some([1.0, 2.0]), when: Some(When::Alternate), looping: Some(Looping::detail(1)), ..p.target.clone().unwrap() };
    p.target = Some(detail);
    p.check().unwrap();
    assert_eq!(Project::from_yaml(&p.to_yaml()).unwrap(), p);
    let with = |f: fn(&mut Target)| {
        let mut next = p.clone();
        f(next.target.as_mut().unwrap());
        next.check().is_err()
    };
    assert!(with(|t| t.every = Some([2.0, 1.0])));
    assert!(with(|t| t.every = Some([0.0, 0.0])));
    assert!(with(|t| t.looping = Some(Looping { track: 1, ..Looping::detail(1) })));
    assert!(with(|t| (t.every, t.when, t.looping) = (None, None, Some(Looping { way_out: true, ..Looping::default() }))));
}

#[test]
fn where_it_went_until_that_was_taken_out_is_no_part_of_the_file() {
    let (mut p, ..) = one();
    let target = Target::new(r"sound\weapons\boing");
    p.taken = Some((3, target.clone()));
    let read = Project::from_yaml(&p.to_yaml()).unwrap();
    assert_eq!((read.taken.as_ref(), read.target.as_ref()), (None, None));
    assert!(!p.to_yaml().contains("boing"));
    assert_eq!(p.as_heard(), read.as_heard());

    let mut history = crate::History::new(read);
    history.edit("Goes into", |p| {
        p.target = Some(target.clone());
        Ok(())
    })
    .unwrap();
    assert_eq!(history.ahead(true).unwrap().target, None);
    assert!(history.ahead(false).is_none());
    history.undo();
    assert_eq!(history.ahead(false).unwrap().target, Some(target));
}

#[test]
fn a_drag_is_worked_out_from_where_it_began_and_can_be_let_go_of() {
    let mut history = crate::History::new(Project::new(8_000));
    let track = history.edit("Track", |p| Ok(p.add_track("a"))).unwrap();
    let louder = |db: f64| move |p: &mut Project| p.track_mut(track).map(|t| t.gain_db += db);
    history.edit("Volume", louder(1.0)).unwrap();
    history.instead("Volume", louder(3.0)).unwrap();
    assert_eq!(history.project().track(track).unwrap().gain_db, 3.0);
    assert_eq!(history.steps().collect::<Vec<_>>(), ["Track", "Volume"]);
    history.forget();
    assert_eq!(history.project().track(track).unwrap().gain_db, 0.0);
    assert_eq!(history.redo(), None);
}

#[test]
fn where_a_save_puts_the_sound_is_no_step_of_its_own() {
    let (chosen, placed) = (Target::new(r"sounds\door"), Target::new(r"halo2\user\mine-1\sounds\door"));
    let mut history = crate::History::new(one().0);
    history.edit("Goes into", |p| { p.target = Some(chosen.clone()); Ok(()) }).unwrap();
    history.edit("Track", |p| Ok(p.add_track("two"))).unwrap();
    history.place_target(placed.clone());
    assert_eq!(history.names(true).collect::<Vec<_>>(), ["Track", "Goes into"]);
    history.undo();
    assert_eq!(history.project().target, Some(placed), "the step before goes into the same place");
    history.undo();
    assert_eq!(history.project().target, None);
}
