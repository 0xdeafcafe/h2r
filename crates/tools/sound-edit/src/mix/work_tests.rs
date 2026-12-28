//! A mix worked out a piece at a time, over made-up sounds (no game data).
use super::super::BLOCK;
use super::super::tests::{
    OVER, RATE, busy, echo, hiss, limiter, loudest, low_tone, play, setup, steepest,
};
use super::*;
use crate::fx::SourceRange;
use crate::project::Ripple;

/// Ways to cut work up: all of it, a piece at a time, and three.
fn cuts() -> [Box<dyn FnMut() -> bool>; 3] {
    let mut n = 0;
    let three = move || {
        n += 1;
        n % 3 != 0
    };
    [Box::new(|| true), Box::new(|| false), Box::new(three)]
}

fn finish(mixer: &mut Mixer) {
    assert!(mixer.work(|| true).unwrap());
    assert!(!mixer.catching_up());
}

/// The first `frames` of what `mixer` plays from its start.
fn from_the_start(mixer: &mut Mixer, frames: usize) -> Vec<f32> {
    mixer.seek(0).unwrap();
    let mut out = vec![0.0; frames * BUS];
    mixer.render(&mut out);
    out
}

/// Every kind of work there is: clips, a track and the mix.
fn all_kinds() -> (Project, Pool) {
    let (mut p, pool) = busy();
    let two = p.tracks[1].clips[0].id;
    p.clip_mut(two).unwrap().effects = vec![Effect::Pitch { semitones: 3.0 }, limiter()].into();
    p.tracks[0].effects = vec![
        Effect::Reverse,
        Effect::NormaliseLoudness {
            lufs: -20.0,
            ceiling_dbfs: -1.0,
        },
        echo(),
    ]
    .into();
    p.effects = vec![limiter(), Effect::NormalisePeak { dbfs: -3.0 }, limiter()].into();
    (p, pool)
}

#[test]
fn the_finished_sound_is_the_same_however_the_work_was_cut_up() {
    let (p, pool) = all_kinds();
    let want = play(&p, &pool, 12_000);
    assert!(want.iter().any(|s| *s != 0.0));
    let mut plain = p.clone();
    plain.effects = Chain::default();
    for track in &mut plain.tracks {
        track.effects = Chain::default();
        track
            .clips
            .iter_mut()
            .for_each(|c| c.effects = Chain::default());
    }
    for mut more in cuts() {
        // Opened, and not played until it is done.
        let mut mixer = Mixer::begin(&p, &pool).unwrap();
        assert!(mixer.catching_up());
        while !mixer.work(&mut more).unwrap() {}
        assert!(!mixer.catching_up());
        let mut out = vec![0.0; 12_000 * BUS];
        mixer.render(&mut out);
        assert!(out == want);

        // Changed as it plays, a block between each go at the work.
        let mut mixer = Mixer::begin(&plain, &pool).unwrap();
        assert!(!mixer.catching_up());
        let mut block = [0.0; 64 * BUS];
        mixer.render(&mut block);
        mixer.change(&p, &pool).unwrap();
        while !mixer.work(&mut more).unwrap() {
            mixer.render(&mut block);
        }
        assert!(from_the_start(&mut mixer, 12_000) == want);
    }
}

#[test]
fn a_clip_is_heard_plain_until_its_effects_have_been_worked_out() {
    let (mut p, pool, _, clips) = setup();
    let plain = play(&p, &pool, 6000);
    p.clip_mut(clips[0]).unwrap().effects = vec![Effect::Reverse].into();
    let mut mixer = Mixer::begin(&p, &pool).unwrap();
    assert_eq!(mixer.behind(), [Behind::Clip(clips[0])]);
    assert!(mixer.clip_sound(clips[0]).is_none());
    assert!(from_the_start(&mut mixer, 6000) == plain);
    finish(&mut mixer);
    assert!(mixer.clip_sound(clips[0]).is_some());
    assert!(from_the_start(&mut mixer, 6000) == play(&p, &pool, 6000));
}

#[test]
fn the_last_finished_version_is_heard_while_a_new_one_is_worked_out() {
    let (mut p, pool, tracks, clips) = setup();
    p.clip_mut(clips[0]).unwrap().effects = vec![Effect::Reverse, echo()].into();
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    let last = play(&p, &pool, 9000);
    let was = mixer.clip_sound(clips[0]).unwrap().clone();
    let old = p.clone();
    p.clip_mut(clips[0]).unwrap().effects = vec![Effect::Pitch { semitones: 5.0 }].into();
    mixer.change(&p, &pool).unwrap();
    assert!(mixer.catching_up() && !mixer.work(|| false).unwrap());
    assert!(from_the_start(&mut mixer, 9000) == last);
    assert!(mixer.clip_sound(clips[0]).unwrap().same(&was));

    // What needs no work is heard at once.
    p.track_mut(tracks[1]).unwrap().mute = true;
    let mut quiet = old.clone();
    quiet.track_mut(tracks[1]).unwrap().mute = true;
    mixer.change(&p, &pool).unwrap();
    assert!(from_the_start(&mut mixer, 9000) == play(&quiet, &pool, 9000));
    finish(&mut mixer);
    assert!(from_the_start(&mut mixer, 9000) == play(&p, &pool, 9000));

    // Turned back before it is done, there is nothing to do.
    let mut mixer = Mixer::new(&old, &pool).unwrap();
    mixer.change(&p, &pool).unwrap();
    mixer.change(&old, &pool).unwrap();
    assert!(!mixer.catching_up());
    assert!(from_the_start(&mut mixer, 9000) == last);
}

#[test]
fn a_clip_that_is_split_or_trimmed_plays_on_where_it_was() {
    let chains = [
        vec![Effect::Reverse],
        vec![
            Effect::Pitch { semitones: 0.0 },
            Effect::HighPass {
                hz: 300.0,
                slope: 12,
            },
        ],
        vec![Effect::Speed { factor: 0.5 }],
        vec![Effect::Speed { factor: 0.5 }, Effect::Reverse, echo()],
    ];
    for (n, chain) in chains.into_iter().enumerate() {
        let (mut p, pool, tracks, clips) = setup();
        p.remove_track(tracks[1]).unwrap();
        p.clip_mut(clips[0]).unwrap().effects = chain.into();
        let before = play(&p, &pool, 14_000);
        let mut mixer = Mixer::new(&p, &pool).unwrap();
        p.split(clips[0], 3000).unwrap();
        mixer.change(&p, &pool).unwrap();
        assert_eq!(mixer.behind().len(), 2, "chain {n}");
        assert!(from_the_start(&mut mixer, 14_000) == before, "chain {n}");
        finish(&mut mixer);
        assert!(from_the_start(&mut mixer, 14_000) == play(&p, &pool, 14_000));
    }

    // Drawn out past what was worked out, the rest is silent until it is.
    let (mut p, pool, tracks, clips) = setup();
    p.remove_track(tracks[1]).unwrap();
    let whole = play(&p, &pool, 6000);
    let clip = p.clip_mut(clips[0]).unwrap();
    clip.effects = vec![Effect::Pitch { semitones: 0.0 }].into();
    (clip.at, clip.from, clip.len) = (2000, 1000, 2000);
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    let clip = p.clip_mut(clips[0]).unwrap();
    (clip.at, clip.from, clip.len) = (1000, 0, 4000);
    mixer.change(&p, &pool).unwrap();
    let out = from_the_start(&mut mixer, 6000);
    assert!(out[..2 * 2000].iter().all(|s| *s == 0.0));
    assert!(out[2 * 2000..2 * 4000] == whole[2 * 2000..2 * 4000]);
    assert!(out[2 * 4000..].iter().all(|s| *s == 0.0));
    finish(&mut mixer);
    assert!(from_the_start(&mut mixer, 6000) == whole);
}

#[test]
fn a_track_and_the_mix_are_heard_as_they_were_until_they_are_done() {
    let (mut p, pool, tracks, clips) = setup();
    let plain = play(&p, &pool, 7000);
    let effects = vec![Effect::Reverse, Effect::Gain { db: -3.0 }];
    p.track_mut(tracks[0]).unwrap().effects = effects.into();
    let mut mixer = Mixer::begin(&p, &pool).unwrap();
    assert_eq!(mixer.behind(), [Behind::Track(tracks[0])]);
    assert!(from_the_start(&mut mixer, 7000) == plain);
    finish(&mut mixer);
    let last = play(&p, &pool, 7000);
    assert!(last != plain && from_the_start(&mut mixer, 7000) == last);

    // What runs after the reverse needs none of the work again.
    p.track_mut(tracks[0]).unwrap().effects.slots[1].effect = Effect::Gain { db: -6.0 };
    mixer.change(&p, &pool).unwrap();
    assert!(!mixer.catching_up());
    let last = play(&p, &pool, 7000);
    assert!(from_the_start(&mut mixer, 7000) == last);

    p.move_clips(&clips[..1], 500, 0, Ripple::Off).unwrap();
    mixer.change(&p, &pool).unwrap();
    assert_eq!(mixer.behind(), [Behind::Track(tracks[0])]);
    assert!(from_the_start(&mut mixer, 7000) == last);
    finish(&mut mixer);
    let last = play(&p, &pool, 7000);
    assert!(from_the_start(&mut mixer, 7000) == last);

    p.effects = vec![Effect::NormalisePeak { dbfs: 0.0 }].into();
    mixer.change(&p, &pool).unwrap();
    assert_eq!(mixer.behind(), [Behind::Mix]);
    assert!(from_the_start(&mut mixer, 7000) == last);
    finish(&mut mixer);
    assert!(from_the_start(&mut mixer, 7000) == play(&p, &pool, 7000));

    // A name makes no sound.
    p.track_mut(tracks[0]).unwrap().name = "other".into();
    mixer.change(&p, &pool).unwrap();
    assert!(!mixer.catching_up());
}

#[test]
fn work_under_way_is_kept_through_an_edit_of_something_else() {
    let (mut p, pool, tracks, clips) = setup();
    p.clip_mut(clips[0]).unwrap().effects = vec![Effect::Pitch { semitones: 4.0 }].into();
    let mut goes = 1;
    let mut mixer = Mixer::begin(&p, &pool).unwrap();
    while !mixer.work(|| false).unwrap() {
        goes += 1;
    }
    let mut mixer = Mixer::begin(&p, &pool).unwrap();
    for _ in 0..goes / 2 {
        assert!(!mixer.work(|| false).unwrap());
    }
    p.track_mut(tracks[1]).unwrap().gain_db = -4.0;
    mixer.change(&p, &pool).unwrap();
    let mut rest = 1;
    while !mixer.work(|| false).unwrap() {
        rest += 1;
    }
    assert_eq!(goes / 2 + rest, goes);
    // An edit of the clip itself starts again.
    let mut mixer = Mixer::begin(&p, &pool).unwrap();
    mixer.work(|| false).unwrap();
    p.clip_mut(clips[0]).unwrap().effects = vec![Effect::Reverse].into();
    mixer.change(&p, &pool).unwrap();
    finish(&mut mixer);
    assert!(from_the_start(&mut mixer, 6000) == play(&p, &pool, 6000));
}

#[test]
fn a_long_clip_takes_many_pieces_and_the_next_heard_goes_first() {
    let (mut p, mut pool) = (Project::new(RATE), Pool::new());
    pool.add(&mut p, "long", "long.wav", &hiss(1, 100_000, 4), &[])
        .unwrap();
    let track = p.add_track("t");
    let first = p.insert_clip(track, "long", 0).unwrap();
    let second = p.insert_clip(track, "long", 200_000).unwrap();
    for (id, db) in [(first, -1.0), (second, -2.0)] {
        p.clip_mut(id).unwrap().effects = vec![Effect::NormalisePeak { dbfs: db }].into();
    }
    let mut mixer = Mixer::begin(&p, &pool).unwrap();
    assert_eq!(mixer.behind(), [Behind::Clip(first), Behind::Clip(second)]);
    mixer.seek(150_000).unwrap();
    assert_eq!(mixer.behind(), [Behind::Clip(second), Behind::Clip(first)]);
    let mut goes = 1;
    while !mixer.work(|| false).unwrap() {
        goes += 1;
    }
    // Each is gathered and then measured, in several pieces.
    assert!(goes >= 2 * 100_000 / GATHERED, "{goes}");
}

#[test]
fn a_version_that_comes_in_as_it_plays_does_not_click() {
    let (mut p, pool) = low_tone(Vec::new());
    let before = play(&p, &pool, 3000);
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    p.tracks[0].clips[0].effects = vec![Effect::NormalisePeak { dbfs: -30.0 }].into();
    let after = play(&p, &pool, 3000);
    let mut out = vec![0.0; 3000 * BUS];
    // At the top of a wave, where a bare change would step the furthest.
    let (head, rest) = out.split_at_mut(500 * BUS);
    mixer.render(head);
    mixer.change(&p, &pool).unwrap();
    for block in rest.chunks_mut(50 * BUS) {
        mixer.render(block);
        mixer.work(|| false).unwrap();
    }
    assert!(!mixer.catching_up());
    let own = steepest(&before).max(steepest(&after));
    let most = (own + (loudest(&before) + loudest(&after)) / OVER) * 1.001;
    let got = steepest(&out);
    assert!(got <= most, "a step of {got}, over {most}");
    assert!(out[500 * BUS..550 * BUS] == before[500 * BUS..550 * BUS]);
    assert!(out[1500 * BUS..] == after[1500 * BUS..]);
}

#[test]
fn what_cannot_be_worked_out_is_refused_before_it_is_begun() {
    let (p, pool, tracks, clips) = setup();
    let short = Effect::NoiseRemoval {
        sample: SourceRange {
            source: "a".into(),
            from: 0,
            len: 10,
        },
        reduce_db: 6.0,
        sensitivity_db: 3.0,
        smooth_bins: 1,
    };
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    let (mut clip, mut track, mut mix) = (p.clone(), p.clone(), p.clone());
    clip.clip_mut(clips[0]).unwrap().effects = vec![short.clone()].into();
    track.track_mut(tracks[0]).unwrap().effects = vec![short.clone(), Effect::Reverse].into();
    mix.effects = vec![short].into();
    for (bad, whose) in [
        (&clip, "clip \"a\": noise_removal: the noise sample is 10"),
        (
            &track,
            "track \"one\": noise_removal: the noise sample is 10",
        ),
        (&mix, "the mix: noise_removal: the noise sample is 10"),
    ] {
        let why = mixer.change(bad, &pool).unwrap_err();
        assert!(why.starts_with(whose), "{why}");
        assert_eq!(mixer.update(bad, &pool).unwrap_err(), why);
        assert!(Mixer::begin(bad, &pool).is_err());
    }
    assert!(!mixer.catching_up() && mixer.project() == &p);
    // Nobody hears it, so nobody learns from it.
    clip.track_mut(tracks[0]).unwrap().mute = true;
    mixer.change(&clip, &pool).unwrap();
}

#[test]
fn the_clip_suffix_can_change_without_rendering_its_prefix_again() {
    let (mut project, pool, _, clips) = setup();
    let clip = clips[0];
    project.clip_mut(clip).unwrap().effects =
        vec![Effect::Reverse, Effect::Gain { db: -3.0 }].into();
    let mut mixer = Mixer::begin(&project, &pool).unwrap();
    finish(&mut mixer);
    let known = mixer.clip_sound(clip).unwrap().clone();
    project.clip_mut(clip).unwrap().effects.slots[1].effect = Effect::Gain { db: -6.0 };
    mixer.change(&project, &pool).unwrap();
    assert!(!mixer.catching_up());
    assert!(mixer.clip_sound(clip).unwrap().same(&known));
    assert_eq!(
        from_the_start(&mut mixer, 6000),
        play(&project, &pool, 6000)
    );
}

#[test]
fn streaming_effects_can_open_and_seek_across_an_hour_long_timeline() {
    let (mut project, pool, tracks, clips) = setup();
    project.remove_track(tracks[1]).unwrap();
    let at = u64::from(project.rate) * 3600;
    let clip = project.clip_mut(clips[0]).unwrap();
    clip.at = at;
    clip.effects = vec![Effect::Invert].into();
    let mut mixer = Mixer::begin(&project, &pool).unwrap();
    assert!(!mixer.catching_up());
    mixer.seek(at).unwrap();
    let mut heard = [0.0; BLOCK * BUS];
    mixer.render(&mut heard);
    let mut original = project;
    original.clip_mut(clips[0]).unwrap().at = 0;
    original.clip_mut(clips[0]).unwrap().effects = Chain::default();
    let clean = play(&original, &pool, BLOCK);
    assert_eq!(
        heard.as_slice(),
        clean.iter().map(|sample| -*sample).collect::<Vec<_>>()
    );
}
