use super::*;
use crate::{Pool, Wave};

fn sample() -> (Project, u64, u64) {
    let mut project = Project::new(8_000);
    let mut pool = Pool::new();
    let wave = Wave {
        channels: 1,
        rate: 8_000,
        pcm: vec![1; 100],
    };
    pool.add(&mut project, "sound", "sound.wav", &wave, &[])
        .unwrap();
    let track = project.add_track("Track");
    let clip = project.insert_clip(track, "sound", 0).unwrap();
    (project, track, clip)
}

#[test]
fn label_points_end_at_the_next_distinct_start_even_if_it_is_not_exported() {
    let (mut project, _, _) = sample();
    let first = project.add_marker(0, "One");
    project.add_marker(0, "Alternate name");
    project.add_label(20, 45, "Two");
    let last = project.add_marker(50, "Three");
    let spans = project.label_spans(&[last, first]).unwrap();
    assert_eq!(
        spans
            .iter()
            .map(|(m, s)| (m.id, s.clone()))
            .collect::<Vec<_>>(),
        vec![(first, 0..20), (last, 50..100)]
    );
}

#[test]
fn repeating_nonadjacent_tracks_keeps_their_rows() {
    let (mut project, first, _) = sample();
    let middle = project.add_track("Middle");
    let last = project.add_track("Last");
    project.insert_clip(last, "sound", 0).unwrap();
    let sel = Selection {
        from: 0,
        to: 25,
        tracks: vec![first, last],
    };
    let copies = project
        .repeat_audio(&On::Range(sel), 2, Ripple::Tracks)
        .unwrap();
    assert_eq!(copies.len(), 4);
    assert!(project.track(middle).unwrap().clips.is_empty());
    assert_eq!(
        project
            .track(last)
            .unwrap()
            .clips
            .iter()
            .map(|c| c.at)
            .collect::<Vec<_>>(),
        vec![0, 25, 50, 75]
    );
}

#[test]
fn repeating_a_stretch_clones_its_labels_and_moves_the_later_ones() {
    let (mut project, track, _) = sample();
    project.add_label(5, 25, "Part");
    project.add_marker(50, "After");
    let sel = Selection {
        from: 0,
        to: 25,
        tracks: vec![track],
    };
    project
        .repeat_audio(&On::Range(sel), 2, Ripple::All)
        .unwrap();
    let found = project
        .marks
        .iter()
        .map(|m| (m.from, m.to))
        .collect::<Vec<_>>();
    assert_eq!(found, [(5, 25), (30, 50), (55, 75), (100, 100)]);
}

#[test]
fn a_quiet_run_can_cross_any_number_of_block_edges() {
    let mut scan = QuietScan::new(10, -30.0, 4).unwrap();
    scan.push(&[[1.0, 0.0], [0.0, 0.0], [0.0, 0.0]]);
    scan.push(&[[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 1.0]]);
    scan.push(&[[0.0, 0.0], [0.0, 0.0]]);
    assert_eq!(scan.finish(), [11..16]);
}

#[test]
fn shortening_two_gaps_leaves_the_requested_amount_from_each() {
    let (mut project, track, _) = sample();
    let sel = Selection {
        from: 0,
        to: 100,
        tracks: vec![track],
    };
    project.add_marker(85, "After");
    project.shorten_quiet(&sel, &[10..20, 60..80], 4).unwrap();
    assert_eq!(project.end(), 78);
    assert_eq!(project.marks[0].from, 63);
}

#[test]
fn crossing_uses_both_channels_when_ranking_a_cut() {
    let audio = Audio::new(2, 8_000, vec![-0.1, -0.2, 0.1, 0.2, -0.1, 1.0, -0.2, 0.4]).unwrap();
    assert_eq!(zero_crossing(&audio, 2, 1), 1);
}

#[test]
fn stretching_a_single_track_moves_the_label_edges_with_its_audio() {
    use crate::project::Change;

    let (mut project, _, clip) = sample();
    project.add_label(10, 90, "Part");
    project.add_marker(120, "Past the clip");
    project
        .change(&On::Clips(vec![clip]), Change::Stretch { percent: 200.0 })
        .unwrap();
    let places = project
        .marks
        .iter()
        .map(|m| (m.from, m.to))
        .collect::<Vec<_>>();
    assert_eq!(places, [(20, 180), (220, 220)]);
}

#[test]
fn aligning_a_clip_moves_its_label_but_leaves_one_shared_with_a_stationary_clip() {
    let (mut project, _, clip) = sample();
    let track = project.add_track("Another track");
    project.insert_clip(track, "sound", 70).unwrap();
    project.add_label(10, 40, "Only first");
    project.add_label(80, 90, "Shared");
    project.align_clips(&[clip], Edge::Start, 20).unwrap();
    let places = project
        .marks
        .iter()
        .map(|m| (m.from, m.to))
        .collect::<Vec<_>>();
    assert_eq!(places, [(30, 60), (80, 90)]);
}

#[test]
fn splitting_a_clip_crops_its_stroke_to_both_pieces() {
    use crate::{
        Mixer,
        fx::{SampleChannel, SampleEdit, SamplePoint},
    };

    let mut project = Project::new(8_000);
    let mut pool = Pool::new();
    let wave = Wave {
        channels: 1,
        rate: 8_000,
        pcm: vec![0; 100],
    };
    pool.add(&mut project, "sound", "sound.wav", &wave, &[])
        .unwrap();
    let track = project.add_track("Track");
    let clip = project.insert_clip(track, "sound", 0).unwrap();
    project
        .clip_mut(clip)
        .unwrap()
        .effects
        .insert(
            Effect::SampleEdit {
                edit: SampleEdit::Draw {
                    channel: SampleChannel::Both,
                    points: vec![
                        SamplePoint {
                            frame: 30,
                            value: 0.25,
                        },
                        SamplePoint {
                            frame: 60,
                            value: 0.75,
                        },
                    ],
                },
            },
            None,
        )
        .unwrap();
    let play = |project: &Project| {
        let mut out = vec![0.0; 200];
        Mixer::new(project, &pool).unwrap().render(&mut out);
        out
    };
    let before = play(&project);
    project.split(clip, 45).unwrap();
    let after = play(&project);
    assert!(before.iter().zip(after).all(|(a, b)| (a - b).abs() < 1e-7));
}

#[test]
fn a_stroke_after_spectral_gain_lands_at_the_same_frame_live_and_offline() {
    use crate::{
        Mixer,
        fx::{SampleChannel, SampleEdit, SamplePoint},
    };

    let mut project = Project::new(8_000);
    let mut pool = Pool::new();
    let wave = Wave {
        channels: 1,
        rate: 8_000,
        pcm: vec![0; 8000],
    };
    pool.add(&mut project, "sound", "sound.wav", &wave, &[])
        .unwrap();
    let track = project.add_track("Track");
    let clip = project.insert_clip(track, "sound", 0).unwrap();
    let chain = Chain::from(vec![
        Effect::SampleEdit {
            edit: SampleEdit::SpectralGain {
                from: 50,
                to: 7000,
                low_hz: 600.0,
                high_hz: 900.0,
                db: -6.0,
            },
        },
        Effect::SampleEdit {
            edit: SampleEdit::Draw {
                channel: SampleChannel::Both,
                points: vec![SamplePoint {
                    frame: 4100,
                    value: 0.75,
                }],
            },
        },
    ]);
    project.clip_mut(clip).unwrap().effects = chain.clone();
    let mut running = Mixer::begin(&project, &pool).unwrap();
    let mut live = vec![0.0; 16000];
    for block in live.chunks_mut(774) {
        running.render(block);
    }
    assert_eq!(live[8200..8202], [0.75; 2]);
    let offline = chain.render(vec![0.0; 16000], 8000, &pool).unwrap();
    assert_eq!(live, offline);
}
