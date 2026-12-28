use std::f64::consts::TAU;

use crate::fx::{Chain, Effect, EffectPoint, presets};
use crate::{Mixer, Pool, Project, Wave};

const RATE: u32 = 8_000;

fn tone(at: usize, hz: f64, amp: f64) -> f32 {
    ((at as f64 * hz * TAU / f64::from(RATE)).sin() * amp) as f32
}

fn through(effect: Effect, samples: Vec<f32>) -> Vec<f32> {
    Chain::from(vec![effect])
        .render(samples, RATE, &Pool::new())
        .unwrap()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |p, &x| p.max(x.abs()))
}

fn synth(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let click = if i % 313 == 312 { 0.6 } else { 0.0 };
            [
                tone(i, 997.0, 0.22) + tone(i, 50.0, 0.12) + click + 0.06,
                tone(i, 2401.0, 0.21) + tone(i, 150.0, 0.1) - 0.04,
            ]
        })
        .collect()
}

#[test]
fn every_new_effect_is_block_invariant_and_bypasses_exactly() {
    let source = synth(8700);
    for (_, effect) in presets::additional() {
        let mut chain = Chain::from(vec![effect.clone()]);
        chain.check().unwrap();
        chain.slots[0].on = false;
        assert_eq!(
            chain.render(source.clone(), RATE, &Pool::new()).unwrap(),
            source
        );
        let wet = through(effect.clone(), source.clone());
        assert!(
            wet.iter().all(|sample| sample.is_finite()),
            "{}",
            effect.name()
        );
        assert_ne!(wet, source, "{}", effect.name());
        assert!(peak(&wet) <= 2.0, "{}", effect.name());

        for scope in 0..3 {
            let (mut project, mut pool) = (Project::new(RATE), Pool::new());
            let wave = Wave {
                rate: RATE,
                channels: 2,
                pcm: source.iter().map(|x| (x * 32768.0) as i16).collect(),
            };
            pool.add(&mut project, "source", "source.wav", &wave, &[])
                .unwrap();
            let track = project.add_track("Track");
            let clip = project.insert_clip(track, "source", 0).unwrap();
            let stack = match scope {
                0 => &mut project.clip_mut(clip).unwrap().effects,
                1 => &mut project.track_mut(track).unwrap().effects,
                _ => &mut project.effects,
            };
            stack.insert(effect.clone(), None).unwrap();
            let mut offline = Mixer::new(&project, &pool).unwrap();
            let mut live = Mixer::begin(&project, &pool).unwrap();
            assert!(live.work(|| true).unwrap());
            assert_eq!(live.frames(), offline.frames(), "{}", effect.name());
            let mut expected = vec![0.0; offline.frames() as usize * 2];
            let mut actual = expected.clone();
            offline.render(&mut expected);
            for block in actual.chunks_mut(113 * 2) {
                live.render(block);
            }
            assert_eq!(actual, expected, "{} at scope {scope}", effect.name());
        }
    }
}

#[test]
fn repairs_pass_clean_audio_and_remove_selected_defects() {
    let clean = vec![0.15; 30];
    assert_eq!(
        through(Effect::ClickRemoval { threshold: 0.2 }, clean.clone()),
        clean
    );
    let mut clicked = clean.clone();
    clicked[14] = -0.8;
    assert_eq!(
        through(Effect::ClickRemoval { threshold: 0.2 }, clicked),
        clean
    );
    assert_eq!(through(Effect::DcOffsetRemoval, clean), vec![0.0; 30]);

    for hz in [50, 60] {
        let hum: Vec<_> = (0..16000)
            .flat_map(|i| [tone(i, f64::from(hz) * 3.0, 0.25); 2])
            .collect();
        let cleared = through(Effect::HumRemoval { hz, harmonics: 4 }, hum);
        assert!(peak(&cleared[16000..]) < 0.001);
    }
    let (bass, hiss): (Vec<_>, Vec<_>) = (0..8000)
        .map(|i| {
            let low = tone(i, 90.0, 0.1);
            let high = tone(i, 3400.0, 0.45);
            ([low; 2], [high; 2])
        })
        .unzip();
    let deess = |input: Vec<[f32; 2]>| {
        through(
            Effect::Deesser {
                hz: 2500.0,
                threshold_db: -24.0,
                reduction_db: 24.0,
            },
            input.into_flattened(),
        )
    };
    assert!(peak(&deess(bass)[4000..]) > 0.09);
    assert!(peak(&deess(hiss)[4000..]) < 0.3);

    let gate = |level| {
        through(
            Effect::NoiseGate {
                threshold_db: -30.0,
                attack_ms: 2.0,
                release_ms: 50.0,
            },
            vec![level; 2048],
        )
    };
    assert_eq!(peak(&gate(0.01)), 0.0);
    assert!(peak(&gate(0.2)) > 0.19);
}

#[test]
fn stereo_and_zero_depth_are_null_tests() {
    let input = synth(40);
    assert_eq!(
        through(Effect::StereoWidth { width: 1.0 }, input.clone()),
        input
    );
    let flipped = through(Effect::Invert, input.clone());
    assert_eq!(through(Effect::Invert, flipped), input);
    let mono = through(Effect::Mono, input.clone());
    for (before, after) in input.chunks_exact(2).zip(mono.chunks_exact(2)) {
        assert_eq!(after, [0.5 * (before[0] + before[1]); 2]);
    }
    assert_eq!(
        through(
            Effect::Tremolo {
                rate_hz: 4.0,
                depth: 0.0
            },
            input.clone()
        ),
        input
    );
    let dry = [
        Effect::Chorus {
            rate_hz: 2.0,
            depth: 0.6,
            mix: 0.0,
        },
        Effect::Flanger {
            rate_hz: 1.0,
            depth: 0.6,
            feedback: 0.5,
            mix: 0.0,
        },
        Effect::Phaser {
            rate_hz: 2.0,
            depth: 0.6,
            mix: 0.0,
        },
        Effect::Wah {
            rate_hz: 2.0,
            depth: 0.6,
            mix: 0.0,
        },
        Effect::Vocoder {
            carrier_hz: 140.0,
            mix: 0.0,
        },
    ];
    for effect in dry {
        assert_eq!(through(effect, input.clone()), input);
    }
}

#[test]
fn changing_a_streaming_clip_does_not_wait_or_step_at_the_block_edge() {
    let (mut project, mut pool) = (Project::new(RATE), Pool::new());
    let wave = Wave {
        channels: 1,
        rate: RATE,
        pcm: vec![20_000; 2000],
    };
    pool.add(&mut project, "tone", "tone.wav", &wave, &[])
        .unwrap();
    let track = project.add_track("Track");
    let clip = project.insert_clip(track, "tone", 0).unwrap();
    let mut mixer = Mixer::begin(&project, &pool).unwrap();
    let mut preceding = [0.0; 2];
    mixer.render(&mut preceding);
    project
        .clip_mut(clip)
        .unwrap()
        .effects
        .insert(Effect::Invert, None)
        .unwrap();
    mixer.change(&project, &pool).unwrap();
    assert!(!mixer.catching_up());
    let mut output = [0.0; 512];
    mixer.render(&mut output);
    assert!((output[0] - preceding[0]).abs() < 0.01);
    let steepest = output.chunks_exact(2).map(|f| f[0]).collect::<Vec<_>>();
    assert!(steepest.windows(2).all(|p| (p[0] - p[1]).abs() < 0.01));
    assert_eq!(output[510], -preceding[0]);
}

#[test]
fn automation_uses_frame_positions_and_survives_yaml_and_reordering() {
    let node = |at, db| EffectPoint {
        at,
        effect: Effect::Gain { db },
    };
    let effect = Effect::Automation {
        offset: 0,
        points: vec![node(4, 0.0), node(12, -20.0)],
    };
    let actual = through(effect.clone(), vec![0.5; 32]);
    assert_eq!(actual[0], 0.5);
    assert!((actual[16] - 0.5 * 10_f32.powf(-0.5)).abs() < 1e-6);
    assert_eq!(actual[30], 0.05);
    let mut p = Project::new(RATE);
    p.effects = vec![effect, Effect::Invert].into();
    p.effects.reorder(0, 1).unwrap();
    p.presets
        .put("Quiet finish".into(), p.effects.clone())
        .unwrap();
    assert_eq!(Project::from_yaml(&p.to_yaml()).unwrap(), p);
}

#[test]
fn generator_is_deterministic_bounded_and_validates_rate_and_levels() {
    use crate::generate::Generator;
    for generator in [
        Generator::Tone { hz: 1200.0 },
        Generator::Noise { seed: 0 },
        Generator::Sweep {
            start_hz: 100.0,
            end_hz: 3900.0,
        },
    ] {
        let a = generator.render(800, RATE, -6.0).unwrap();
        assert_eq!(a, generator.render(800, RATE, -6.0).unwrap());
        assert_eq!((a.pcm[0], a.pcm[799], a.frames()), (0, 0, 800));
        assert!(a.pcm.iter().all(|&s| s.unsigned_abs() <= 16_424));
        assert!(a.pcm.iter().any(|&s| s != 0));
        assert!(generator.render(0, RATE, -6.0).is_err());
    }
    assert!(
        Generator::Tone { hz: 4000.0 }
            .render(800, RATE, -6.0)
            .is_err()
    );
}
