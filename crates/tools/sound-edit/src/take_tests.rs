//! Takes from invented blocks (no device, no game data).
use super::*;

fn setup() -> (Project, Pool, u64) {
    let mut project = Project::new(8_000);
    let track = project.add_track("voice");
    (project, Pool::new(), track)
}

#[test]
fn blocks_of_any_length_make_one_clip_where_it_began() {
    let (mut project, mut pool, track) = setup();
    let mut take = Take::start(2, 8_000).unwrap();
    assert_eq!(take.append(&[0.5, -0.25, 0.125]), 0.5);
    // Half a frame is not counted until the rest of it comes.
    assert_eq!(take.frames(), 1);
    assert_eq!(take.append_i16(&[-32768]), 1.0);
    assert_eq!(take.append(&[f32::NAN, 0.0]), 0.0);
    assert_eq!(take.frames(), 3);
    let done = take
        .finish(
            &mut project,
            &mut pool,
            (track, 500),
            "take 1",
            "takes/1.wav",
        )
        .unwrap();
    assert_eq!(done.wave.pcm, [16384, -8192, 4096, -32768, 0, 0]);
    let clip = project.clip(done.clip).unwrap();
    assert_eq!((clip.at, clip.len, clip.take), (500, 3, true));
    assert_eq!(pool.get("take 1").unwrap().frame(1), [0.125, -1.0]);
    project.check().unwrap();
}

#[test]
fn what_the_device_heard_late_is_left_out() {
    let mut take = Take::start(1, 8_000).unwrap();
    take.append(&[0.1; 7]);
    take.late(1.0).unwrap();
    assert_eq!(take.frames(), 0);
    take.append(&[0.2; 3]);
    assert_eq!(take.samples(), [0.2; 2]);
    assert!(take.late(-1.0).is_err() && take.late(f64::NAN).is_err());
}

#[test]
fn a_new_take_mutes_the_ones_under_it_and_another_can_be_chosen() {
    let (mut project, mut pool, track) = setup();
    let mut ids = Vec::new();
    for (name, at) in [("1", 0), ("2", 50), ("3", 500)] {
        let mut take = Take::start(1, 8_000).unwrap();
        take.append(&[0.5; 100]);
        ids.push(
            take.finish(&mut project, &mut pool, (track, at), name, name)
                .unwrap()
                .clip,
        );
    }
    let mutes = |p: &Project| {
        ids.iter()
            .map(|&id| p.clip(id).unwrap().mute)
            .collect::<Vec<_>>()
    };
    assert_eq!(mutes(&project), [true, false, false]);
    project.choose_take(ids[0]).unwrap();
    assert_eq!(mutes(&project), [false, true, false]);
}

#[test]
fn an_empty_take_and_a_track_that_is_gone_are_refused() {
    let (mut project, mut pool, track) = setup();
    assert!(Take::start(3, 8_000).is_err());
    assert!(Take::start(1, 0).is_err());
    let mut take = Take::start(1, 8_000).unwrap();
    let mut end = |take: &Take, track| take.finish(&mut project, &mut pool, (track, 0), "a", "a");
    assert!(end(&take, track).is_err());
    take.append(&[0.5]);
    assert!(end(&take, 99).is_err());
    assert!(project.sources.is_empty());
}

#[test]
fn a_comp_picks_multiple_takes_without_muting_their_unselected_parts() {
    let (mut project, mut pool, track) = setup();
    let mut add = |name| {
        let mut take = Take::start(1, 8_000).unwrap();
        take.append(&[0.5; 100]);
        take.finish(&mut project, &mut pool, (track, 0), name, name)
            .unwrap()
            .clip
    };
    let a = add("a");
    let b = add("b");
    let parts = [
        CompPart {
            clip: a,
            from: 20,
            to: 40,
        },
        CompPart {
            clip: b,
            from: 50,
            to: 70,
        },
    ];
    let picks = comp(&mut project, &parts).unwrap();
    assert_eq!(project.clip(picks[0]).unwrap().source, "a");
    assert_eq!(project.clip(picks[1]).unwrap().source, "b");
    let sounding: Vec<_> = project
        .track(track)
        .unwrap()
        .clips
        .iter()
        .filter(|c| !c.mute)
        .map(|c| (c.source.as_str(), c.at, c.end()))
        .collect();
    assert_eq!(
        sounding,
        [
            ("b", 0, 20),
            ("a", 20, 40),
            ("b", 40, 50),
            ("b", 50, 70),
            ("b", 70, 100)
        ]
    );
    assert_eq!(project.sources.len(), 2);
    project.check().unwrap();
    let before = project.to_yaml();
    let overlapping = [
        CompPart {
            clip: picks[0],
            from: 20,
            to: 30,
        },
        CompPart {
            clip: picks[0],
            from: 29,
            to: 35,
        },
    ];
    assert!(comp(&mut project, &overlapping).is_err());
    assert_eq!(project.to_yaml(), before);
}

#[test]
fn placed_comp_keeps_the_join_and_matches_measured_levels() {
    let (mut project, mut pool, track) = setup();
    let destination = project.add_track("Chosen");
    let mut add = |name, db| {
        let wave = crate::generate::Generator::Tone { hz: 400.0 }.render(8000, 8000, db).unwrap();
        Take::finish_wave(wave, &mut project, &mut pool, (track, 0), name, name, None).unwrap().clip
    };
    let (left, right) = (add("left", -8.0), add("right", -14.0));
    let parts = [CompPart { clip: left, from: 800, to: 3210 }, CompPart { clip: right, from: 3210, to: 7200 }];
    let settings = CompSettings { join_frames: 80, quiet_joins: true, match_loudness: true,
        place: Some((destination, 4000)), discard_unused: true };
    let chosen = place_comp(&mut project, &pool, &parts, settings).unwrap();
    let (a, b) = (project.clip(chosen[0]).unwrap(), project.clip(chosen[1]).unwrap());
    assert_eq!((a.at, a.end(), b.end()), (4000, b.at, 10400));
    assert_eq!((a.fade_out.len, b.fade_in.len), (80, 80));
    assert!((-6.2..-5.8).contains(&a.gain_db));
    assert_eq!(b.gain_db, 0.0);
    assert_eq!(project.track(destination).unwrap().clips.len(), 2);
    assert!(project.track(track).unwrap().clips.iter().all(|clip| clip.end() <= 800 || clip.at >= 7200));
    project.check().unwrap();
}

#[test]
fn cleaning_measures_hum_and_clicks_and_proposes_editable_settings() {
    let rate = 8_000;
    for hz in [50, 60] {
        let mut pcm: Vec<_> = (0..rate * 3)
            .map(|i| {
                let time = f64::from(i) / f64::from(rate);
                let hum = (std::f64::consts::TAU * f64::from(hz) * time).sin() * 0.02;
                let voice = if i < rate {
                    0.0
                } else {
                    (std::f64::consts::TAU * 400.0 * time).sin() * 0.20
                };
                (hum + voice) as f32
            })
            .collect();
        pcm[200] = 0.95;
        let audio = crate::Audio::new(1, rate, pcm).unwrap();
        let cleanup = analyse(&audio, "take", 0, u64::from(rate) * 3).unwrap();
        assert_eq!(cleanup.hum_hz, Some(hz));
        assert!(cleanup.quiet.from < u64::from(rate));
        assert!(cleanup.floor_db.unwrap() < -33.0);
        let names: Vec<_> = cleanup
            .effects
            .active()
            .map(crate::fx::Effect::name)
            .collect();
        assert_eq!(
            names,
            ["click_removal", "hum_removal", "normalise_loudness"]
        );
    }
}

#[test]
fn cleaning_uses_the_broadband_floor_only_when_the_recording_has_a_quiet_part() {
    let rate = 8_000;
    let mut rand = 17u32;
    let pcm: Vec<_> = (0..rate * 3)
        .map(|i| {
            rand = rand.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let floor = ((rand >> 16) as f32 / 32_768.0 - 1.0) * 0.008;
            if i < rate {
                floor
            } else {
                (std::f32::consts::TAU * i as f32 * 0.05).sin() * 0.20 + floor
            }
        })
        .collect();
    let audio = crate::Audio::new(1, rate, pcm).unwrap();
    let cleanup = analyse(&audio, "mic", 0, u64::from(rate) * 3).unwrap();
    assert_eq!(cleanup.hum_hz, None);
    assert!(
        cleanup
            .effects
            .active()
            .any(|e| e.name() == "noise_removal")
    );
    let no_voice = analyse(&audio, "mic", 0, u64::from(rate)).unwrap();
    assert!(
        !no_voice
            .effects
            .active()
            .any(|e| e.name() == "noise_removal")
    );
}
