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
        duration: None,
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
            return Observation {
                time,
                duration: None,
                face: None,
            };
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

#[test]
fn an_input_contact_between_output_ticks_keeps_its_nearest_tick() {
    let (mut take, calibration) = take(|_, time| face(time, 0.8, false));
    let time = 2.0 + 20.48 / 30.0;
    take.observations.push(face(time, 0.0, true));
    let tracks = clean(
        &take,
        &calibration,
        Clean {
            start: 2.0,
            end: 5.0,
            audio: &[],
        },
    )
    .unwrap();
    assert_eq!(tracks.mouth_curve()[20], 0);
    assert_eq!(tracks.samples[20].track.get(Channel::LeftBlink), 1.0);
    assert!(tracks.mouth_curve()[19] > 170);
    assert!(tracks.mouth_curve()[21] > 170);
}

#[test]
fn stretches_keep_other_face_controls_and_encode_the_bound_pose_frame() {
    use crate::face::{BlendWeights, PoseBinding, SourceTrack, Stretch, blend};

    let mut sample = Sample::default();
    sample.track.set(Channel::Open, 0.6);
    sample.track.set(Channel::LeftBlink, 0.75);
    let face = Tracks {
        start: 0.0,
        samples: vec![sample; 4],
    };
    let mut words = Track::default();
    words.set(Channel::Closed, 1.0);
    let mut sound = Track::default();
    sound.set(Channel::Open, 0.3);
    let result = blend(
        &face,
        Some(&[words.clone(), words]),
        Some(&[sound.clone(), sound.clone(), sound.clone(), sound]),
        &[
            Stretch {
                from: 0,
                to: 1,
                source: SourceTrack::Face,
                weights: None,
            },
            Stretch {
                from: 1,
                to: 2,
                source: SourceTrack::Words,
                weights: None,
            },
            Stretch {
                from: 2,
                to: 3,
                source: SourceTrack::Sound,
                weights: None,
            },
            Stretch {
                from: 3,
                to: 4,
                source: SourceTrack::Blend,
                weights: Some(BlendWeights {
                    face: 0.4,
                    words: 0.0,
                    sound: 0.6,
                }),
            },
        ],
    )
    .unwrap();
    assert_eq!(result.mouth_curve(), [153, 0, 77, 107]);
    assert!(
        result
            .samples
            .iter()
            .all(|s| s.track.get(Channel::LeftBlink) == 0.75)
    );
    let bytes = result
        .facial(&[PoseBinding {
            frame: 2,
            channel: Channel::LeftBlink,
            gain: 1.0,
        }])
        .unwrap();
    let i16_at = |i| i16::from_le_bytes(bytes[i..i + 2].try_into().unwrap());
    assert_eq!(i16_at(0), 3);
    assert_eq!(i16_at(2), 0x096c);
    assert_eq!(i16_at(16), 0);
    assert_eq!(i16_at(24), 2);
    assert_eq!(
        (i16_at(28), i16_at(30), i16_at(32), i16_at(34)),
        (0, 7_500, 3, 7_500)
    );
}

#[test]
fn voice_uses_presentation_time_and_keeps_gaps_silent() {
    use crate::face::Audio;

    let take = FaceTake {
        source: Source::File("test".into()),
        observations: Vec::new(),
        audio: vec![
            Audio {
                time: 20.9,
                rate: 10,
                pcm: vec![7, 8, 9],
            },
            Audio {
                time: 21.4,
                rate: 10,
                pcm: vec![4, 5, 6],
            },
        ],
    };
    assert_eq!(
        take.voice(21.0, 21.6).unwrap(),
        Some((10, vec![8, 9, 0, 0, 4, 5]))
    );
    assert_eq!(take.voice(10.0, 11.0).unwrap(), None);
}

#[test]
fn a_slow_video_keeps_the_duration_of_its_last_picture() {
    let (mut take, _) = take(|_, time| face(time, 0.4, false));
    let last = take.observations.last_mut().unwrap();
    last.duration = Some(0.1);
    let end = last.time + 0.1;
    assert_eq!(take.end_time(), Some(end));
}
