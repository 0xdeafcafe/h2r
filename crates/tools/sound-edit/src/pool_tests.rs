//! Sources over invented waves (no game data).
use super::*;

fn ramp(channels: u16, frames: i16) -> Wave {
    let pcm = (0..frames)
        .flat_map(|i| (0..channels as i16).map(move |c| i * 10 + c))
        .collect();
    Wave {
        channels,
        rate: 8_000,
        pcm,
    }
}

#[test]
fn a_mono_frame_is_both_sides_and_past_the_end_is_silence() {
    let a = Audio::from_wave(&ramp(1, 4)).unwrap();
    assert_eq!(a.frame(1), [10.0 / 32768.0; 2]);
    assert_eq!(a.frame(4), [0.0; 2]);
    let b = Audio::from_wave(&ramp(2, 4)).unwrap();
    assert_eq!(b.stereo(3, 2), [30.0 / 32768.0, 31.0 / 32768.0, 0.0, 0.0]);
}

#[test]
fn a_source_is_heard_through_its_own_edits() {
    let mut project = Project::new(8_000);
    let mut pool = Pool::new();
    let wave = ramp(1, 80);
    let edits = [Edit::Trim {
        start_ms: 1.0,
        end_ms: Some(3.0),
    }];
    pool.add(&mut project, "a", "sounds/a.wav", &wave, &edits)
        .unwrap();
    assert_eq!(project.sources["a"].frames, 16);
    assert_eq!(pool.get("a").unwrap().frame(0)[0], 80.0 / 32768.0);
    assert!(pool.add(&mut project, "a", "b.wav", &wave, &[]).is_err());
}

#[test]
fn a_source_at_another_rate_is_brought_to_the_projects() {
    let mut project = Project::new(16_000);
    let mut pool = Pool::new();
    pool.add(&mut project, "a", "a.wav", &ramp(2, 100), &[])
        .unwrap();
    let a = pool.get("a").unwrap();
    assert_eq!((a.rate(), a.channels(), a.frames()), (16_000, 2, 200));
    assert_eq!(project.sources["a"].frames, 200);
}

#[test]
fn a_file_that_changed_is_not_loaded_into_a_project_over_the_old_one() {
    let mut project = Project::new(8_000);
    Pool::new()
        .add(&mut project, "a", "a.wav", &ramp(1, 100), &[])
        .unwrap();
    let track = project.add_track("t");
    project.insert_clip(track, "a", 0).unwrap();
    let mut pool = Pool::new();
    assert!(pool.check(&project).unwrap_err().contains("not loaded"));
    assert!(pool.load(&project, "a", &ramp(1, 99)).is_err());
    assert!(pool.load(&project, "b", &ramp(1, 100)).is_err());
    pool.load(&project, "a", &ramp(1, 100)).unwrap();
    pool.check(&project).unwrap();
}

#[test]
fn a_zero_crossing_is_the_nearest_rise_in_reach() {
    let samples = (0..100)
        .map(|i| (std::f32::consts::TAU * (i as f32 + 0.5) / 20.0).sin())
        .collect();
    let a = Audio::new(1, 8_000, samples).unwrap();
    // It rises between 19 and 20, 39 and 40, and so on.
    assert_eq!(a.zero_crossing(23, 8), 20);
    assert_eq!(a.zero_crossing(37, 8), 40);
    assert_eq!(a.zero_crossing(30, 3), 30);
}
