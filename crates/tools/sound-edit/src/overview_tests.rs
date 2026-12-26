//! Waveforms of made-up sounds (no game data).
use super::*;

/// Noise that is the same every time.
fn hiss(len: usize, mut seed: u32) -> Vec<f32> {
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 2001) as f32 / 1000.0 - 1.0
        })
        .collect()
}

fn whole(channels: usize, samples: &[f32]) -> Overview {
    let mut o = Overview::new(channels);
    assert!(o.work(samples, || true));
    o
}

/// A column worked out from every one of its samples.
fn slow(samples: &[f32], ch: usize, side: usize, a: usize, b: usize) -> Column {
    let part: Vec<f32> = (a..b).map(|i| samples[i * ch + side]).collect();
    let power: f64 = part.iter().map(|s| f64::from(*s).powi(2)).sum();
    Column {
        min: part.iter().copied().fold(f32::INFINITY, f32::min),
        max: part.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        rms: (power / part.len() as f64).sqrt() as f32,
    }
}

#[test]
fn a_column_is_exact_at_every_zoom() {
    let frames = 100_003;
    let samples = hiss(frames * 2, 1);
    let o = whole(2, &samples);
    for (from, to, width) in [
        (0, frames, 1),
        (0, frames, 7),
        (0, frames, 90),
        (1, frames - 1, 13),
        (511, 80_000, 101),
        (300, 5300, 1000),
    ] {
        let step = (to - from) as f64 / width as f64;
        for side in 0..2 {
            let columns = o.columns(&samples, side, from as f64, to as f64, width);
            assert_eq!(columns.len(), width);
            for (x, c) in columns.iter().enumerate() {
                let edge = |x: usize| (from as f64 + x as f64 * step).floor() as usize;
                let (c, want) = (c.unwrap(), slow(&samples, 2, side, edge(x), edge(x + 1)));
                assert_eq!(
                    (c.min, c.max),
                    (want.min, want.max),
                    "{from}..{to} / {width} at {x}"
                );
                assert!((c.rms - want.rms).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn the_work_stops_when_told_and_what_is_done_can_be_drawn() {
    let samples = hiss(100_000, 2);
    let mut o = Overview::new(1);
    assert!(!o.work(&samples, || false));
    assert_eq!(o.frames(), PIECE);
    let columns = o.columns(&samples, 0, 0.0, 100_000.0, 10);
    assert_eq!(
        columns[0],
        whole(1, &samples).columns(&samples, 0, 0.0, 100_000.0, 10)[0]
    );
    assert!(columns[0].is_some() && columns[2..].iter().all(Option::is_none));
    // Close in there is nothing to wait for.
    assert!(
        o.columns(&samples, 0, 90_000.0, 91_000.0, 10)
            .iter()
            .all(Option::is_some)
    );
    let mut goes = 1;
    while !o.work(&samples, || false) {
        goes += 1;
    }
    assert_eq!(goes, 100_000usize.div_ceil(PIECE) - 1);
}

#[test]
fn a_take_that_grows_ends_as_if_it_had_come_at_once() {
    let samples = hiss(2 * 30_000, 3);
    let mut o = Overview::new(2);
    let mut to = 0;
    for more in [1, 255, 256, 700, 5000, 20_000, 3788] {
        to += more;
        assert!(o.work(&samples[..to * 2], || true));
        assert_eq!(o.frames(), to);
    }
    assert_eq!(to, 30_000);
    let at_once = whole(2, &samples);
    for width in [1, 3, 40] {
        let draw = |o: &Overview| o.columns(&samples, 1, 0.0, 30_000.0, width);
        for (a, b) in draw(&o).iter().zip(&draw(&at_once)) {
            let (a, b) = (a.unwrap(), b.unwrap());
            assert!((a.min, a.max) == (b.min, b.max) && (a.rms - b.rms).abs() < 1e-6);
        }
    }
}

#[test]
fn closer_than_a_column_a_frame_the_line_joins_up() {
    let samples = [0.0, 1.0, -1.0, 0.5];
    let o = whole(1, &samples);
    let c: Vec<Column> = o
        .columns(&samples, 0, 0.0, 3.0, 12)
        .into_iter()
        .map(Option::unwrap)
        .collect();
    assert_eq!((c[0].min, c[0].max), (0.0, 0.25));
    assert_eq!((c[3].max, c[4].max, c[4].min), (1.0, 1.0, 0.5));
    for pair in c.windows(2) {
        assert!(pair[0].max >= pair[1].min && pair[1].max >= pair[0].min);
    }
}

#[test]
fn outside_the_sound_there_is_silence() {
    let samples = [0.5; 1000];
    let o = whole(1, &samples);
    let c = o.columns(&samples, 0, -1000.0, 2000.0, 3);
    assert_eq!(c[0], Some(Column::default()));
    assert_eq!(
        c[1],
        Some(Column {
            min: 0.5,
            max: 0.5,
            rms: 0.5
        })
    );
    assert_eq!(c[2], Some(Column::default()));
    assert_eq!(
        o.columns(&samples, 0, 5.0, 5.0, 2),
        [Some(Column::default()); 2]
    );
    assert!(o.columns(&samples, 0, 0.0, 5.0, 0).is_empty());
}

#[test]
fn sounds_share_one_budget_and_those_off_show_are_forgotten() {
    let sound = |seed| Audio::new(1, 8_000, hiss(3 * PIECE, seed)).unwrap();
    let (a, b) = (sound(4), sound(5));
    let mut all = Overviews::new();
    assert_eq!((all.get(&a).frames(), all.get(&b).frames()), (0, 0));
    let mut left = 4;
    let done = all.work(|| {
        left -= 1;
        left > 0
    });
    assert!(!done);
    assert_eq!(
        (all.get(&a).frames(), all.get(&b).frames()),
        (3 * PIECE, PIECE)
    );
    assert!(all.work(|| true));

    all.tidy();
    all.get(&b);
    all.tidy();
    // `a` starts again; `b` was kept.
    assert_eq!((all.get(&b).frames(), all.get(&a).frames()), (3 * PIECE, 0));
}
