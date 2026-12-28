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

/// Noise that is the same every time.
fn noise(channels: u16, rate: u32, frames: usize) -> Wave {
    let mut seed = 21u32;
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
        rate,
        pcm,
    }
}

/// What a source was in one go: its edits, then the project's rate.
fn in_one_go(wave: &Wave, edits: &[Edit], rate: u32) -> Audio {
    let edited = crate::render(wave, edits).unwrap();
    Audio::from_wave(&edited).unwrap().at_rate(rate).unwrap()
}

/// Ways to cut work up: all of it, a piece at a time, and three.
fn cuts() -> [Box<dyn FnMut() -> bool>; 3] {
    let mut n = 0;
    let three = move || {
        n += 1;
        n % 3 != 0
    };
    [Box::new(|| true), Box::new(|| false), Box::new(three)]
}

#[test]
fn a_source_is_the_same_however_its_work_was_cut_up() {
    let edits = [
        Edit::Trim {
            start_ms: 10.0,
            end_ms: None,
        },
        Edit::FadeIn { ms: 20.0 },
        Edit::Normalise {
            lufs: -20.0,
            ceiling_dbfs: -1.0,
        },
    ];
    for (channels, rate) in [(1, 8_000), (2, 22_050), (2, 16_000), (1, 44_100)] {
        let wave = noise(channels, rate, 5_000);
        let want = in_one_go(&wave, &edits, 16_000);
        let mut whole = (Project::new(16_000), Pool::new());
        whole
            .1
            .add(&mut whole.0, "a", "a.wav", &wave, &edits)
            .unwrap();
        for mut more in cuts() {
            let what = format!("{channels} channels at {rate} Hz");
            let (mut project, mut pool) = (Project::new(16_000), Pool::new());
            let mut loading = Loading::add(&project, "a", "a.wav", wave.clone(), &edits).unwrap();
            while !loading.work(&mut more).unwrap() {}
            loading.finish(&mut project, &mut pool).unwrap();
            assert!(pool.get("a").unwrap().samples() == want.samples(), "{what}");
            assert!(
                whole.1.get("a").unwrap().samples() == want.samples(),
                "{what}"
            );
            assert_eq!(project, whole.0);

            // And opened again from the saved project.
            let mut pool = Pool::new();
            let mut loading = Loading::load(&project, "a", wave.clone()).unwrap();
            while !loading.work(&mut more).unwrap() {}
            loading.finish(&mut project, &mut pool).unwrap();
            assert!(pool.get("a").unwrap().samples() == want.samples(), "{what}");
            assert_eq!(project, whole.0);
        }
    }
}

#[test]
fn a_source_is_worked_out_a_little_at_a_time() {
    let project = Project::new(16_000);
    let mut loading = Loading::add(&project, "a", "a.wav", noise(1, 8_000, 5_000), &[]).unwrap();
    let mut pieces = 1;
    while !loading.work(|| false).unwrap() {
        pieces += 1;
    }
    // 10,000 frames at the new rate.
    assert!(pieces >= 10_000 / CONVERTED, "{pieces}");
    assert!(loading.work(|| false).unwrap(), "done stays done");
}

#[test]
fn a_source_that_cannot_be_had_changes_nothing() {
    let (mut project, mut pool) = (Project::new(8_000), Pool::new());
    let wave = || ramp(1, 100);
    let add = |project: &Project, wave| Loading::add(project, "a", "a.wav", wave, &[]);

    let early = add(&project, wave()).unwrap();
    let why = early.finish(&mut project, &mut pool).unwrap_err();
    assert_eq!(why, "a is not worked out yet");
    let mut empty = add(&project, ramp(1, 0)).unwrap();
    assert_eq!(empty.work(|| true).unwrap_err(), "the sound is empty");
    let trim = [Edit::Trim {
        start_ms: 50.0,
        end_ms: None,
    }];
    let mut trimmed = Loading::add(&project, "a", "a.wav", wave(), &trim).unwrap();
    let why = trimmed.work(|| true).unwrap_err();
    assert!(why.starts_with("edit 0: trim leaves nothing"), "{why}");
    assert!(project.sources.is_empty() && pool.get("a").is_none());

    // Two of one name at once: the second is refused at the end.
    let (mut one, mut two) = (
        add(&project, wave()).unwrap(),
        add(&project, wave()).unwrap(),
    );
    assert!(one.work(|| true).unwrap() && two.work(|| true).unwrap());
    one.finish(&mut project, &mut pool).unwrap();
    let why = two.finish(&mut project, &mut pool).unwrap_err();
    assert_eq!(why, "a is a source already");

    let mut other = Loading::load(&project, "a", ramp(1, 99)).unwrap();
    assert!(other.work(|| true).unwrap());
    let why = other.finish(&mut project, &mut pool).unwrap_err();
    assert_eq!(why, "a.wav: 99 frames, the project was made over 100");
    assert_eq!(pool.get("a").unwrap().frames(), 100);
}

#[test]
fn converting_a_clip_changes_its_channels_and_preserves_playable_length() {
    let raw: Vec<_> = (0..96).flat_map(|_| [0.5, 0.25]).collect();
    let audio = Audio::new(2, 44_100, raw).unwrap();
    let mono = audio.converted_wave(8, 41, 44_100, 1).unwrap();
    assert_eq!(mono.pcm, [12_288; 41]);
    let converted = audio.converted_wave(8, 41, 22_050, 1).unwrap();
    assert_eq!(converted.frames(), 21);
    assert!(Audio::from_wave(&converted).unwrap().at_rate(44_100).unwrap().frames() >= 41);
    assert!(audio.converted_wave(88, 41, 22_050, 1).is_err());
}
