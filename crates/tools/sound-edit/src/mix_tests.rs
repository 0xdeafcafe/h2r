//! The mixer over made-up sounds (no game data).
use super::*;
use crate::Wave;
use crate::envelope::{Fade, Shape};
use crate::fx::{Band, BandShape, SourceRange};
use crate::project::Ripple;

const RATE: u32 = 8_000;

/// Noise that is the same every time.
fn hiss(channels: u16, frames: usize, mut seed: u32) -> Wave {
    let pcm = (0..frames * usize::from(channels))
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 20_001) as i16 - 10_000
        })
        .collect();
    Wave {
        channels,
        rate: RATE,
        pcm,
    }
}

/// A mono clip "a" of 4000 frames at 1000 on the first track, a stereo clip
/// "b" of 3000 at 2000 on the second.
fn setup() -> (Project, Pool, [u64; 2], [u64; 2]) {
    let (mut p, mut pool) = (Project::new(RATE), Pool::new());
    pool.add(&mut p, "a", "a.wav", &hiss(1, 4000, 1), &[])
        .unwrap();
    pool.add(&mut p, "b", "b.wav", &hiss(2, 3000, 2), &[])
        .unwrap();
    let tracks = [p.add_track("one"), p.add_track("two")];
    let clips = [
        p.insert_clip(tracks[0], "a", 1000).unwrap(),
        p.insert_clip(tracks[1], "b", 2000).unwrap(),
    ];
    (p, pool, tracks, clips)
}

fn play(p: &Project, pool: &Pool, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    Mixer::new(p, pool).unwrap().render(&mut out);
    out
}

fn near(a: &[f32], b: &[f32], by: f32) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

fn echo() -> Effect {
    Effect::Echo {
        delay_ms: 50.0,
        feedback: 0.5,
        mix: 0.5,
    }
}

fn limiter() -> Effect {
    Effect::Limiter {
        ceiling_dbfs: 0.0,
        release_ms: 20.0,
    }
}

/// Every kind of thing at once.
fn busy() -> (Project, Pool) {
    let (mut p, pool, tracks, clips) = setup();
    let noise = SourceRange {
        source: "a".into(),
        from: 0,
        len: 2000,
    };
    let a = p.clip_mut(clips[0]).unwrap();
    a.fade_in = Fade::new(500, Shape::Smooth);
    a.volume.set(100, -3.0);
    a.volume.set(2100, -20.0);
    a.effects = vec![Effect::Speed { factor: 1.25 }, echo()].into();
    let two = p.track_mut(tracks[1]).unwrap();
    two.pan = 0.3;
    two.volume.set(3000, 0.0);
    two.volume.set(4000, 6.0);
    two.effects = vec![
        Effect::NoiseRemoval {
            sample: noise,
            reduce_db: 6.0,
            sensitivity_db: 3.0,
            smooth_bins: 1,
        },
        Effect::Eq {
            bands: vec![Band {
                shape: BandShape::Peak,
                hz: 900.0,
                gain_db: 4.0,
                q: 1.0,
            }],
        },
    ]
    .into();
    p.effects = vec![limiter()].into();
    p.gain_db = -2.0;
    (p, pool)
}

#[test]
fn a_mixer_can_go_to_the_thread_that_plays() {
    fn sent<T: Send>() {}
    sent::<Mixer>();
}

#[test]
fn an_untouched_clip_is_its_source_where_it_was_put() {
    let (mut p, pool, tracks, _) = setup();
    p.track_mut(tracks[1]).unwrap().mute = true;
    let out = play(&p, &pool, 6000);
    let a = pool.get("a").unwrap();
    assert!(out[..2000].iter().all(|s| *s == 0.0) && out[10_000..].iter().all(|s| *s == 0.0));
    assert!(out[2000..10_000] == a.stereo(0, 4000));
    assert_eq!(Mixer::new(&p, &pool).unwrap().frames(), 5000);
}

#[test]
fn tracks_add_up_and_mute_and_solo_take_them_out() {
    let (mut p, pool, tracks, _) = setup();
    let both = play(&p, &pool, 6000);
    p.track_mut(tracks[0]).unwrap().solo = true;
    let one = play(&p, &pool, 6000);
    p.track_mut(tracks[0]).unwrap().solo = false;
    p.track_mut(tracks[0]).unwrap().mute = true;
    let two = play(&p, &pool, 6000);
    let sum: Vec<f32> = one.iter().zip(&two).map(|(a, b)| a + b).collect();
    assert!(sum == both && one != both && two != both);
}

#[test]
fn the_same_project_sounds_the_same_whatever_the_blocks() {
    let (p, pool) = busy();
    let whole = play(&p, &pool, 9000);
    let mut parts = vec![0.0; 18_000];
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    for block in parts.chunks_mut(2 * 701) {
        mixer.render(block);
    }
    assert!(parts == whole);
    assert_eq!(mixer.position(), 9000);
    assert!(whole.iter().any(|s| *s != 0.0));
}

#[test]
fn gain_pan_and_volume_lines_are_heard() {
    let (mut p, pool, tracks, clips) = setup();
    p.track_mut(tracks[1]).unwrap().mute = true;
    let plain = play(&p, &pool, 6000);
    let track = p.track_mut(tracks[0]).unwrap();
    track.pan = 1.0;
    track.volume.set(0, -20.0);
    p.clip_mut(clips[0]).unwrap().gain_db = 20.0;
    p.gain_db = 20.0;
    let out = play(&p, &pool, 6000);
    let (out, _) = out.as_chunks::<2>();
    let (plain, _) = plain.as_chunks::<2>();
    // Hard right: nothing on the left, and the right no louder for it.
    assert!(out.iter().all(|f| f[0] == 0.0));
    assert!(
        out.iter()
            .zip(plain)
            .all(|(a, b)| (a[1] - b[1] * 10.0).abs() < 1e-4)
    );
}

#[test]
fn a_split_and_a_crossfade_of_a_sound_with_itself_change_nothing() {
    let (mut p, pool, tracks, clips) = setup();
    p.track_mut(tracks[1]).unwrap().mute = true;
    let before = play(&p, &pool, 6000);
    let right = p.split(clips[0], 3000).unwrap();
    assert!(play(&p, &pool, 6000) == before);
    for shape in [Shape::Linear, Shape::Smooth, Shape::Slow, Shape::Fast] {
        let mut q = p.clone();
        q.crossfade(clips[0], right, 400, shape).unwrap();
        assert!(near(&play(&q, &pool, 6000), &before, 1e-6), "{shape:?}");
    }
}

#[test]
fn a_chain_sounds_the_same_on_a_clip_a_track_and_the_mix() {
    let (mut p, pool, tracks, clips) = setup();
    p.remove_track(tracks[1]).unwrap();
    p.clip_mut(clips[0]).unwrap().at = 0;
    let chain: Chain = vec![
        Effect::HighPass {
            hz: 300.0,
            slope: 12,
        },
        Effect::Reverse,
        Effect::NormalisePeak { dbfs: -6.0 },
        limiter(),
        echo(),
    ]
    .into();
    let (mut on_clip, mut on_track, mut on_mix) = (p.clone(), p.clone(), p.clone());
    on_clip.clip_mut(clips[0]).unwrap().effects = chain.clone();
    on_track.track_mut(tracks[0]).unwrap().effects = chain.clone();
    on_mix.effects = chain;
    let out = play(&on_clip, &pool, 9000);
    assert!(out != play(&p, &pool, 9000));
    assert!(out == play(&on_track, &pool, 9000));
    assert!(out == play(&on_mix, &pool, 9000));
    // The echo rings on: 10 repeats of 400 frames.
    for q in [&on_clip, &on_track, &on_mix] {
        assert_eq!(Mixer::new(q, &pool).unwrap().frames(), 4000 + 4000);
    }
}

#[test]
fn an_effect_that_holds_the_sound_back_does_not_make_it_late() {
    let (mut p, pool, tracks, _) = setup();
    let plain = play(&p, &pool, 6000);
    p.track_mut(tracks[0]).unwrap().effects = vec![limiter()].into();
    p.effects = vec![limiter(), limiter()].into();
    assert!(near(&play(&p, &pool, 6000), &plain, 1e-6));
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    mixer.seek(2500).unwrap();
    let mut out = vec![0.0; 2000];
    mixer.render(&mut out);
    assert!(near(&out, &plain[5000..7000], 1e-6));
}

#[test]
fn a_place_gone_to_sounds_as_it_does_played_up_to() {
    let (p, pool) = busy();
    let whole = play(&p, &pool, 10_000);
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    for at in [4321, 0, 8150] {
        mixer.seek(at).unwrap();
        assert_eq!(mixer.position(), at);
        let mut out = vec![0.0; 2000];
        mixer.render(&mut out);
        let at = at as usize * 2;
        assert!(near(&out, &whole[at..at + 2000], 2e-3), "{at}");
    }
}

#[test]
fn an_edit_while_playing_is_heard_from_the_next_block() {
    let (mut p, pool, tracks, clips) = setup();
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    let mut out = vec![0.0; 2 * 2500];
    mixer.render(&mut out);
    p.track_mut(tracks[0]).unwrap().gain_db = -6.0;
    p.split(clips[1], 3000).unwrap();
    p.track_mut(tracks[1]).unwrap().effects = vec![limiter()].into();
    p.effects = vec![limiter()].into();
    mixer.update(&p, &pool).unwrap();
    assert_eq!(mixer.position(), 2500);
    mixer.render(&mut out);
    let after = play(&p, &pool, 5000);
    assert!(near(&out, &after[5000..], 1e-6));
}

#[test]
fn an_echo_rings_on_after_its_clip_is_taken_away() {
    let (mut p, pool, tracks, _) = setup();
    p.remove_track(tracks[1]).unwrap();
    p.track_mut(tracks[0]).unwrap().effects = vec![echo()].into();
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    let mut out = vec![0.0; 2 * 3000];
    mixer.render(&mut out);
    p.tracks[0].clips.clear();
    mixer.update(&p, &pool).unwrap();
    mixer.render(&mut out);
    assert!(out[..400].iter().any(|s| *s != 0.0));
    // Played afresh there is nothing.
    assert!(play(&p, &pool, 6000).iter().all(|s| *s == 0.0));
}

#[test]
fn a_project_that_cannot_be_played_leaves_the_last_one_playing() {
    let (p, pool, _, clips) = setup();
    let want = play(&p, &pool, 3000);
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    let mut bad = p.clone();
    bad.clip_mut(clips[0]).unwrap().len = 9999;
    assert!(mixer.update(&bad, &pool).is_err());
    assert!(
        mixer
            .update(&p, &Pool::new())
            .unwrap_err()
            .contains("not loaded")
    );
    // Too little noise to learn from is found only when the effect starts.
    let mut bad = p.clone();
    bad.effects = vec![Effect::NoiseRemoval {
        sample: SourceRange {
            source: "a".into(),
            from: 0,
            len: 10,
        },
        reduce_db: 6.0,
        sensitivity_db: 3.0,
        smooth_bins: 1,
    }]
    .into();
    assert!(
        mixer
            .update(&bad, &pool)
            .unwrap_err()
            .starts_with("the mix: noise_removal")
    );
    assert_eq!(mixer.project(), &p);
    let mut out = vec![0.0; 6000];
    mixer.render(&mut out);
    assert!(out == want);
}

#[test]
fn only_a_clip_that_changed_is_worked_out_again() {
    let (mut p, pool, _, clips) = setup();
    for id in clips {
        p.clip_mut(id).unwrap().effects = vec![Effect::Reverse].into();
    }
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    let before = clips.map(|id| mixer.clip_sound(id).unwrap().clone());
    p.move_clips(&clips, 50, 0, Ripple::Off).unwrap();
    p.clip_mut(clips[1]).unwrap().len -= 1;
    mixer.update(&p, &pool).unwrap();
    assert!(mixer.clip_sound(clips[0]).unwrap().same(&before[0]));
    assert!(!mixer.clip_sound(clips[1]).unwrap().same(&before[1]));
}

#[test]
fn a_whole_signal_effect_on_a_track_follows_its_clips() {
    let (mut p, pool, tracks, clips) = setup();
    p.track_mut(tracks[0]).unwrap().effects = vec![Effect::Reverse].into();
    p.effects = vec![Effect::NormalisePeak { dbfs: 0.0 }].into();
    let mut mixer = Mixer::new(&p, &pool).unwrap();
    p.clip_mut(clips[0]).unwrap().at = 0;
    p.track_mut(tracks[1]).unwrap().mute = true;
    mixer.update(&p, &pool).unwrap();
    let mut out = vec![0.0; 2 * 6000];
    mixer.render(&mut out);
    assert!(out == play(&p, &pool, 6000));
    assert_eq!(out.iter().fold(0f32, |m, s| m.max(s.abs())), 1.0);
}
