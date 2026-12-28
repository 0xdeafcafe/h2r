//! Mixes to files over made-up sounds (no game data).
use std::f64::consts::TAU;

use super::*;
use crate::project::Loop;

fn sine(channels: u16, rate: u32, hz: f64, amp: f64, frames: usize) -> Wave {
    let pcm = (0..frames)
        .flat_map(|i| {
            let v = (amp * (TAU * hz * i as f64 / f64::from(rate)).sin()).round() as i16;
            vec![v; usize::from(channels)]
        })
        .collect();
    Wave {
        channels,
        rate,
        pcm,
    }
}

fn open(wave: &Wave) -> (Project, Pool) {
    Project::from_sound("sounds/a.wav", wave, &[]).unwrap()
}

fn out(rate: u32, channels: u16) -> Output {
    Output {
        rate,
        channels,
        dither: true,
    }
}

#[test]
fn an_untouched_sound_mixes_down_to_itself() {
    for channels in [1, 2] {
        let wave = sine(channels, 44_100, 440.0, 20_000.0, 5000);
        let (p, pool) = open(&wave);
        let done = mixdown(&p, &pool, None, &out(44_100, channels)).unwrap();
        assert_eq!((done.wave == wave, done.clipped), (true, 0));
    }
}

#[test]
fn a_mix_is_made_at_the_games_rates_and_no_other() {
    let (p, pool) = open(&sine(1, 48_000, 440.0, 20_000.0, 48_000));
    for rate in GAME_RATES {
        let wave = mixdown(&p, &pool, None, &out(rate, 2)).unwrap().wave;
        assert_eq!(
            (wave.rate, wave.channels, wave.frames()),
            (rate, 2, rate as usize)
        );
        assert!((wave.levels().peak_dbfs - 20.0 * (20_000f64 / 32_768.0).log10()).abs() < 0.05);
    }
    assert!(mixdown(&p, &pool, None, &out(48_000, 1)).is_err());
    assert!(mixdown(&p, &pool, None, &out(44_100, 3)).is_err());
}

#[test]
fn a_range_is_that_part_of_the_whole() {
    let wave = sine(1, 44_100, 440.0, 20_000.0, 5000);
    let (p, pool) = open(&wave);
    let part = mixdown(&p, &pool, Some((1000, 1500)), &out(44_100, 1))
        .unwrap()
        .wave;
    assert_eq!(part.pcm, wave.pcm[1000..1500]);
    // Past the end is silence; a range of nothing is refused.
    let past = mixdown(&p, &pool, Some((4990, 5010)), &out(44_100, 1))
        .unwrap()
        .wave;
    assert_eq!((past.frames(), &past.pcm[10..]), (20, &[0i16; 10][..]));
    assert!(mixdown(&p, &pool, Some((700, 700)), &out(44_100, 1)).is_err());
}

#[test]
fn dither_keeps_what_rounding_would_lose() {
    // A level of a quarter of a step: plain rounding makes it silence.
    let wave = Wave {
        channels: 1,
        rate: 44_100,
        pcm: vec![64; 40_000],
    };
    let (mut p, pool) = open(&wave);
    p.gain_db = 20.0 * (0.25f64 / 64.0).log10();
    let mean = |w: &Wave| w.pcm.iter().map(|&s| f64::from(s)).sum::<f64>() / w.pcm.len() as f64;
    let plain = Output {
        dither: false,
        ..out(44_100, 1)
    };
    assert_eq!(mean(&mixdown(&p, &pool, None, &plain).unwrap().wave), 0.0);
    let with = mixdown(&p, &pool, None, &out(44_100, 1)).unwrap();
    assert!(
        (mean(&with.wave) - 0.25).abs() < 0.02,
        "{}",
        mean(&with.wave)
    );
    assert!(with.wave.pcm.iter().all(|s| s.abs() <= 2));
    // The same every time.
    assert_eq!(mixdown(&p, &pool, None, &out(44_100, 1)).unwrap(), with);
}

#[test]
fn a_mix_that_is_too_loud_says_so() {
    let (mut p, pool) = open(&sine(1, 44_100, 440.0, 20_000.0, 5000));
    p.gain_db = 12.0;
    let done = mixdown(&p, &pool, None, &out(44_100, 1)).unwrap();
    assert!(done.clipped > 1000);
    assert_eq!(done.wave.pcm.iter().max(), Some(&32_767));
}

#[test]
fn a_mix_goes_through_the_games_codec() {
    let (p, pool) = open(&sine(2, 44_100, 440.0, 10_000.0, 1000));
    let wave = mixdown(&p, &pool, None, &out(44_100, 2)).unwrap().wave;
    let coded = adpcm(&wave).unwrap();
    // 16 blocks of 64 frames, 36 bytes a side.
    assert_eq!(coded.len(), 16 * 72);
    let back = audio::adpcm::decode(&coded, 2).unwrap();
    // The codec takes a few frames to find its step.
    let off = wave
        .pcm
        .iter()
        .zip(&back)
        .skip(128)
        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
        .max();
    assert!(off.unwrap() < 1500, "{off:?}");
}

#[test]
fn a_loop_is_cut_in_three_with_a_body_of_whole_blocks() {
    let wave = Wave {
        channels: 1,
        rate: 44_100,
        pcm: (0..5000).collect(),
    };
    let (mut p, pool) = open(&wave);
    assert!(
        loop_parts(&p, &pool, &out(44_100, 1), 0.0)
            .unwrap_err()
            .contains("no loop points")
    );
    p.loop_points = Some(Loop {
        from: 1000,
        to: 3010,
    });
    let parts = loop_parts(&p, &pool, &out(44_100, 1), 0.0).unwrap();
    let (start, end) = (parts.start.unwrap(), parts.end.unwrap());
    // 2010 frames is nearest to 31 blocks.
    assert_eq!(parts.body.pcm, wave.pcm[1000..1000 + 31 * 64]);
    assert_eq!(end.pcm, wave.pcm[1000 + 31 * 64..]);
    // 24 frames of silence fill the start out to 16.
    assert_eq!(start.frames(), 1024);
    assert_eq!(
        (&start.pcm[..24], &start.pcm[24..]),
        (&[0i16; 24][..], &wave.pcm[..1000])
    );
}

/// The largest step from one sample to the next, end to start included.
fn roughest(wave: &Wave) -> i32 {
    let next = wave.pcm.iter().cycle().skip(1);
    let steps = wave
        .pcm
        .iter()
        .zip(next)
        .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs());
    steps.max().unwrap()
}

#[test]
fn a_seam_hides_the_jump_back() {
    // 2560 frames is not a whole number of periods, so a bare loop jumps.
    let wave = sine(1, 44_100, 300.0, 10_000.0, 6000);
    let smooth = 10_000.0 * TAU * 300.0 / 44_100.0 * 1.5;
    for from in [0, 1300] {
        let (mut p, pool) = open(&wave);
        p.loop_points = Some(Loop {
            from,
            to: from + 2560,
        });
        let bare = loop_parts(&p, &pool, &out(44_100, 1), 0.0).unwrap();
        assert!(
            f64::from(roughest(&bare.body)) > 2.0 * smooth,
            "{}",
            roughest(&bare.body)
        );
        let made = loop_parts(&p, &pool, &out(44_100, 1), 10.0).unwrap();
        assert_eq!(made.body.frames(), 2560);
        assert!(
            f64::from(roughest(&made.body)) < smooth,
            "{}",
            roughest(&made.body)
        );
        // The end carries on from where the body leaves off.
        let (last, first) = (made.body.pcm[2559], made.end.unwrap().pcm[0]);
        assert!(f64::from((i32::from(last) - i32::from(first)).abs()) < smooth);
        assert_eq!(made.start.is_some(), from > 0);
    }
}

#[test]
fn a_join_that_jumps_is_told_from_one_that_does_not() {
    // A period is four blocks: ten of them, and a quarter more.
    let wave = sine(1, 44_100, 44_100.0 / 256.0, 10_000.0, 6000);
    let (mut p, pool) = open(&wave);
    for (len, clicks) in [(2560, false), (2624, true)] {
        p.loop_points = Some(Loop { from: 0, to: len });
        let parts = loop_parts(&p, &pool, &out(44_100, 1), 0.0).unwrap();
        let join = parts.join(5.0);
        assert_eq!(join.samples.len(), 440);
        assert_eq!(
            join.samples[219],
            f32::from(*parts.body.pcm.last().unwrap()) / 32768.0
        );
        assert_eq!(join.samples[220], f32::from(parts.body.pcm[0]) / 32768.0);
        assert_eq!(
            join.clicks(),
            clicks,
            "{len}: a jump of {} by steps of {}",
            join.jump,
            join.usual
        );
    }
    // No more on each side than there is.
    p.loop_points = Some(Loop { from: 0, to: 64 });
    let parts = loop_parts(&p, &pool, &out(44_100, 1), 0.0).unwrap();
    assert_eq!(parts.join(5.0).samples.len(), 128);
}

#[test]
fn one_mix_is_cut_at_every_loop_as_the_project_is() {
    let wave = sine(2, 44_100, 300.0, 10_000.0, 6000);
    let (mut p, pool) = open(&wave);
    let all = LoopMix::new(
        play(Mixer::new(&p, &pool).unwrap(), Mixer::frames),
        p.rate,
        &out(44_100, 2),
    )
    .unwrap();
    for (from, to, seam) in [(0, 2560, 0.0), (1300, 3860, 10.0), (4000, 9000, 5.0)] {
        let points = Loop { from, to };
        p.loop_points = Some(points);
        assert_eq!(
            all.cut(points, seam),
            loop_parts(&p, &pool, &out(44_100, 2), seam)
        );
    }
    p.seam_ms = 10_001.0;
    assert!(p.check().unwrap_err().contains("seam_ms"));
}

#[test]
fn a_loop_past_the_end_of_the_sound_is_filled_with_silence() {
    let (mut p, pool) = open(&sine(2, 44_100, 300.0, 10_000.0, 100));
    p.loop_points = Some(Loop { from: 0, to: 640 });
    let parts = loop_parts(&p, &pool, &out(44_100, 2), 5.0).unwrap();
    assert_eq!(
        (parts.body.frames(), parts.start, parts.end),
        (640, None, None)
    );
}

#[test]
fn a_mixer_that_is_playing_mixes_down_as_its_project_does_and_plays_on() {
    let (mut project, pool) = open(&sine(1, 22_050, 440.0, 8_000.0, 4_000));
    let clip = project.tracks[0].clips[0].id;
    project
        .clip_mut(clip)
        .unwrap()
        .effects
        .insert(crate::fx::Effect::Reverse, None)
        .unwrap();
    let mut mixer = Mixer::begin(&project, &pool).unwrap();
    mixer.seek(700).unwrap();
    let made = mixdown_of(&mixer, None, &out(22_050, 1)).unwrap();
    assert_eq!(
        made,
        mixdown(&project, &pool, None, &out(22_050, 1)).unwrap()
    );
    assert_eq!(mixer.position(), 700);
}

#[test]
fn label_mixdowns_match_ranges_through_a_stateful_effect() {
    let wave = sine(1, 44_100, 440.0, 20_000.0, 30_000);
    let (mut project, pool) = open(&wave);
    project.effects.insert(crate::fx::Effect::Echo {
        delay_ms: 15.0,
        feedback: 0.4,
        mix: 0.5,
    }, None).unwrap();
    let a = project.add_label(3900, 6300, "One");
    let b = project.add_label(4975, 9300, "Two");
    let mixer = Mixer::new(&project, &pool).unwrap();
    let output = out(32_000, 1);
    let got = label_mixdowns_of(&mixer, &[b, a], &output).unwrap();
    assert_eq!(got.iter().map(|(mark, _)| mark.id).collect::<Vec<_>>(), vec![a, b]);
    assert_eq!(got[0].1, mixdown_of(&mixer, Some((3900, 6300)), &output).unwrap());
    assert_eq!(got[1].1, mixdown_of(&mixer, Some((4975, 9300)), &output).unwrap());
    assert!(label_mixdowns_of(&mixer, &[a], &out(48_000, 1)).is_err());
    let ordinary = label_waves_of(&mixer, &[a], &out(48_000, 2)).unwrap();
    assert_eq!(ordinary[0].1.wave.rate, 48_000);
    assert_eq!(ordinary[0].1.wave.channels, 2);
}
