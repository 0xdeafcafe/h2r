//! Spectrograms of made-up tones (no game data).
use std::f64::consts::TAU;

use super::*;

const RATE: u32 = 48_000;

fn tone(hz: f64, amp: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| (amp * (TAU * hz * i as f64 / f64::from(RATE)).sin()) as f32)
        .collect()
}

fn open(samples: Vec<f32>, size: usize) -> Spectrogram {
    Spectrogram::new(&Audio::new(1, RATE, samples).unwrap(), size).unwrap()
}

fn view(from: f64, to: f64, width: usize) -> View {
    View {
        from,
        to,
        width,
        height: 100,
        low_hz: 0.0,
        high_hz: 10_000.0,
        scale: Scale::Linear,
    }
}

fn finished(s: &mut Spectrogram, v: &View) -> Picture {
    s.want(v);
    assert!(s.work(|| true));
    let p = s.picture(v);
    assert_eq!(p.missing, 0);
    p
}

/// The loudest row of column `x` and its level.
fn loudest(p: &Picture, x: usize) -> (usize, f64) {
    let column = (0..p.height).map(|y| p.levels[y * p.width + x]);
    let (y, level) = column
        .enumerate()
        .max_by_key(|&(y, v)| (v, p.height - y))
        .unwrap();
    (y, level_db(level))
}

#[test]
fn a_tone_is_a_line_at_its_pitch_and_level() {
    // The middle of a bin: 40 of 1024 at 48 kHz.
    let hz = 40.0 * 48_000.0 / 1024.0;
    let mut s = open(tone(hz, 0.5, 48_000), 1024);
    for (from, to, width) in [
        (10_000.0, 12_000.0, 50),
        (0.0, 48_000.0, 60),
        (10_000.0, 10_100.0, 40),
    ] {
        let p = finished(&mut s, &view(from, to, width));
        for x in width / 4..width * 3 / 4 {
            let (y, level) = loudest(&p, x);
            // 100 Hz a row, from the top.
            assert!(y.abs_diff(99 - (hz / 100.0) as usize) <= 1, "row {y}");
            assert!((level + 6.0).abs() <= 1.0, "{level}");
        }
        // Far from it there is next to nothing.
        assert!(level_db(p.levels[10 * width + width / 2]) < -60.0);
    }
}

#[test]
fn a_scale_puts_a_tone_where_it_says() {
    let mut s = open(tone(1000.0, 0.5, 24_000), 4096);
    let place = |s: &mut Spectrogram, scale, low_hz| {
        let v = View {
            low_hz,
            high_hz: 16_000.0,
            scale,
            ..view(8000.0, 16_000.0, 20)
        };
        loudest(&finished(s, &v), 10).0
    };
    // 1 kHz is 2 octaves up of 6 from 250 Hz, a third of the way.
    assert!(place(&mut s, Scale::Log, 250.0).abs_diff(66) <= 1);
    assert!(place(&mut s, Scale::Linear, 0.0).abs_diff(93) <= 1);
    let mel = (1.0f64 + 1000.0 / 700.0).ln() / (1.0f64 + 16_000.0 / 700.0).ln();
    assert!(place(&mut s, Scale::Mel, 0.0).abs_diff(99 - (mel * 100.0) as usize) <= 1);
}

#[test]
fn the_work_stops_when_told_and_ends_the_same_however_it_is_cut_up() {
    let samples = tone(3000.0, 0.3, 40_000);
    let v = view(0.0, 40_000.0, 100);
    let mut s = open(samples.clone(), 512);
    let whole = finished(&mut s, &v);

    let mut s = open(samples, 512);
    s.want(&v);
    assert_eq!(s.picture(&v).missing, 100);
    assert!(!s.work(|| false));
    let some = s.picture(&v).missing;
    assert!((1..100).contains(&some), "{some}");
    let mut goes = 0;
    while !s.work(|| false) {
        goes += 1;
        // Asking again, as each frame does, loses nothing.
        s.want(&v);
        assert!(goes < 1000);
    }
    assert_eq!(s.picture(&v), whole);
}

#[test]
fn a_column_costs_no_more_than_a_few_spectra_far_out() {
    // Seen whole, its spectra side by side would be 4500 columns.
    let mut s = open(vec![0.25; 288_000], 256);
    let v = view(0.0, 288_000.0, 100);
    s.want(&v);
    let mut columns = 0;
    let done = s.work(|| {
        columns += 1;
        true
    });
    assert!(done && columns <= 200 + 2 * COLUMNS as usize, "{columns}");
}

#[test]
fn closing_in_shows_the_further_view_until_there_has_been_time() {
    let mut s = open(tone(3000.0, 0.5, 48_000), 512);
    finished(&mut s, &view(0.0, 48_000.0, 50));
    let near = view(20_000.0, 22_000.0, 10);
    s.want(&near);
    let p = s.picture(&near);
    assert_eq!(p.missing, 10);
    assert!((loudest(&p, 5).1 + 6.0).abs() <= 2.0);
}

#[test]
fn what_is_outside_the_sound_or_past_its_highest_pitch_is_blank() {
    let mut s = open(tone(3000.0, 0.5, 10_000), 512);
    let v = View {
        high_hz: 48_000.0,
        ..view(-10_000.0, 20_000.0, 30)
    };
    let p = finished(&mut s, &v);
    let column = |x: usize| (0..100).map(|y| p.levels[y * 30 + x]).collect::<Vec<_>>();
    assert!(column(5).iter().chain(&column(25)).all(|v| *v == 0));
    assert!(column(15)[..49].iter().all(|v| *v == 0) && column(15).iter().any(|v| *v > 0));
    let nothing = View { high_hz: 0.0, ..v };
    s.want(&nothing);
    assert!(s.work(|| true) && s.picture(&nothing).levels.iter().all(|v| *v == 0));
}

#[test]
fn a_spectrum_is_of_a_size_that_can_be_worked_out() {
    let audio = Audio::new(1, RATE, vec![0.0; 10]).unwrap();
    for size in [0, 128, 1000, 32_768] {
        assert!(Spectrogram::new(&audio, size).is_err(), "{size}");
    }
}

#[test]
fn the_tiles_kept_stay_within_their_room() {
    let mut s = open(vec![0.0; 100], 16_384);
    let most = ROOM / (COLUMNS as usize * s.power.len());
    // Each look is at another place; the sound is only as long as it says.
    for i in 0..most as u64 + 20 {
        s.tiles.entry((0, i)).or_default().seen = i;
    }
    s.clock = most as u64 + 20;
    s.want(&view(0.0, 100.0, 10));
    assert_eq!(s.tiles.len(), most);
    // The one in view is there, and the oldest went.
    assert!(s.tiles.contains_key(&(0, 0)) && !s.tiles.contains_key(&(0, 1)));
}
