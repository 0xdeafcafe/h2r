use super::*;
use crate::{
    Source,
    face::{FaceFrame, Landmarks, Observation, Point, Region},
};

fn region(points: &[[f32; 2]]) -> Region {
    Region {
        points: points
            .iter()
            .map(|&picture| Point {
                picture,
                face: picture,
            })
            .collect(),
        confidence: 1.0,
        precision: Vec::new(),
    }
}

fn oval(x: f32, y: f32, width: f32, height: f32) -> Region {
    region(&[
        [x - width / 2.0, y],
        [x, y - height / 2.0],
        [x + width / 2.0, y],
        [x, y + height / 2.0],
    ])
}

fn face(time: f64, open: f32, blink: bool) -> Observation {
    Observation {
        time,
        face: Some(FaceFrame {
            time,
            bounds: [0.2, 0.2, 0.6, 0.66],
            aspect: 1.0,
            angles: [Some(0.0); 3],
            points: Landmarks {
                all: region(&[[0.5, 0.5]]),
                eyes: [
                    oval(0.4, 0.4, 0.08, if blink { 0.001 } else { 0.027 }),
                    oval(0.6, 0.4, 0.08, 0.027),
                ],
                brows: [oval(0.4, 0.35, 0.1, 0.02), oval(0.6, 0.35, 0.1, 0.02)],
                pupils: [region(&[[0.4, 0.4]]), region(&[[0.6, 0.4]])],
                inner_lips: oval(0.5, 0.62, 0.12, 0.10 * open),
                outer_lips: oval(0.5, 0.62, 0.15, 0.02 + 0.10 * open),
                ..Landmarks::default()
            },
        }),
    }
}

fn take(make: impl Fn(usize, f64) -> Observation) -> (FaceTake, Calibration) {
    let mut observations: Vec<_> = (0..60)
        .map(|tick| face(tick as f64 / 30.0, if tick < 30 { 0.0 } else { 1.0 }, false))
        .collect();
    let calibration = Calibration::from_observations(&observations, 0.0).unwrap();
    observations.extend((0..90).map(|i| make(i, 2.0 + i as f64 / 30.0)));
    (
        FaceTake {
            source: Source::File("test".into()),
            observations,
            audio: Vec::new(),
        },
        calibration,
    )
}

#[test]
fn five_hertz_speech_keeps_height_and_timing() {
    let signal = |i: usize| 0.55 + 0.4 * (std::f32::consts::TAU * i as f32 / 6.0).cos();
    let (take, calibration) = take(|i, time| face(time, signal(i), false));
    let cleaned = clean(
        &take,
        &calibration,
        Clean {
            start: 2.0,
            end: 5.0,
            audio: &[],
        },
    )
    .unwrap();
    let open = |i: usize| cleaned.samples[i].track.get(Channel::Open);
    for peak in (12..78).step_by(6) {
        assert!(
            (open(peak) - signal(peak)).abs() < 0.04,
            "peak at {peak}: {}",
            open(peak)
        );
        assert!(open(peak) > open(peak - 1) && open(peak) > open(peak + 1));
    }
}

#[test]
fn closure_and_one_frame_blink_are_kept_and_half_a_second_is_marked() {
    let (take, calibration) = take(|i, time| {
        if (35..50).contains(&i) {
            return Observation { time, face: None };
        }
        face(time, if i == 20 { 0.0 } else { 0.9 }, i == 25)
    });
    let mut audio = vec![AudioCue::default(); 90];
    audio[40] = AudioCue {
        closure: true,
        open: Some(0.08),
    };
    let cleaned = clean(
        &take,
        &calibration,
        Clean {
            start: 2.0,
            end: 5.0,
            audio: &audio,
        },
    )
    .unwrap();
    assert_eq!(cleaned.mouth_curve()[20], 0);
    assert_eq!(cleaned.mouth_curve()[40], 0);
    assert_eq!(cleaned.samples[25].track.get(Channel::LeftBlink), 1.0);
    assert!(cleaned.samples[24].track.get(Channel::LeftBlink) < 0.1);
    assert!(
        cleaned.samples[35..50]
            .iter()
            .all(|sample| sample.guessed & 1 == 1)
    );
    assert!(cleaned.samples[41].track.get(Channel::Open) > 0.75);
    assert_eq!(cleaned.samples[34].guessed & 1, 0);
    assert_eq!(cleaned.samples[50].guessed & 1, 0);
}
