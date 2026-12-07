//! The beat finder over invented click tracks (no game data).
use super::*;

/// Decaying 1 kHz bursts of 30 ms, one per beat from `start_ms`.
fn clicks(bpm: f64, start_ms: f64, secs: f64, rate: u32, channels: u16) -> Wave {
    let r = f64::from(rate);
    let ch = usize::from(channels);
    let frames = (secs * r) as usize;
    let mut pcm = vec![0i16; frames * ch];
    let len = (0.03 * r) as usize;
    let mut t = start_ms / 1000.0;
    while t < secs {
        let at = (t * r).round() as usize;
        for i in 0..len.min(frames.saturating_sub(at)) {
            let x = i as f64;
            let s =
                (std::f64::consts::TAU * 1000.0 * x / r).sin() * (-x / (0.006 * r)).exp() * 20000.0;
            for c in 0..ch {
                pcm[(at + i) * ch + c] = s as i16;
            }
        }
        t += 60.0 / bpm;
    }
    Wave {
        channels,
        rate,
        pcm,
    }
}

#[test]
fn a_120_bpm_click_track_is_found_with_its_first_beat() {
    let t = detect(&clicks(120.0, 250.0, 8.0, 22050, 1)).expect("a beat");
    assert!((t.bpm - 120.0).abs() <= 1.5, "{t:?}");
    assert!((t.offset_ms - 250.0).abs() <= 15.0, "{t:?}");
    assert!((t.beat_ms - 60_000.0 / t.bpm).abs() < 1e-9);
    assert!((0.1..=1.0).contains(&t.confidence), "{t:?}");
}

#[test]
fn a_100_bpm_stereo_click_track_is_found() {
    let t = detect(&clicks(100.0, 100.0, 8.0, 22050, 2)).expect("a beat");
    assert!((t.bpm - 100.0).abs() <= 1.5, "{t:?}");
    assert!((t.offset_ms - 100.0).abs() <= 15.0, "{t:?}");
}

#[test]
fn silence_has_no_beat() {
    let w = Wave {
        channels: 1,
        rate: 22050,
        pcm: vec![0; 22050 * 4],
    };
    assert_eq!(detect(&w), None);
}

#[test]
fn a_clip_under_two_seconds_has_no_beat() {
    assert_eq!(detect(&clicks(120.0, 0.0, 1.0, 22050, 1)), None);
}

fn hand_built() -> Tempo {
    Tempo {
        bpm: 120.0,
        beat_ms: 500.0,
        offset_ms: 100.0,
        confidence: 1.0,
    }
}

#[test]
fn snap_takes_the_nearest_beat_never_below_zero() {
    let t = hand_built();
    assert_eq!(t.snap(820.0), 600.0);
    assert_eq!(t.snap(860.0), 1100.0);
    assert_eq!(t.snap(100.0), 100.0);
    assert_eq!(t.snap(0.0), 100.0);
    // The nearest beat would be -400 ms: the first beat at or after 0 instead.
    assert_eq!(t.snap(-300.0), 100.0);
    let late = Tempo {
        offset_ms: 400.0,
        ..t
    };
    assert_eq!(late.snap(100.0), 400.0);
    assert_eq!(late.snap(160.0), 400.0);
}

#[test]
fn beats_lists_the_range_inclusive() {
    let t = hand_built();
    assert_eq!(t.beats(0.0, 1600.0), vec![100.0, 600.0, 1100.0, 1600.0]);
    assert_eq!(t.beats(100.0, 100.0), vec![100.0]);
    assert_eq!(t.beats(101.0, 1599.0), vec![600.0, 1100.0]);
    assert!(t.beats(700.0, 650.0).is_empty());
    let bad = Tempo { beat_ms: 0.0, ..t };
    assert!(bad.beats(0.0, 1000.0).is_empty());
    assert_eq!(bad.snap(42.0), 42.0);
}
