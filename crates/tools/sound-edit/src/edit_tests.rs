//! The edits a piece at a time against each written out in one go, on
//! made-up noise longer than a piece (no game data).
use super::*;

const RATE: u32 = 8_000;

fn noise(frames: usize) -> Wave {
    let mut seed = 3u32;
    let pcm = (0..frames * 2)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 30_001) as i16 - 15_000
        })
        .collect();
    Wave {
        channels: 2,
        rate: RATE,
        pcm,
    }
}

/// Each sample of `wave` by the factor `k` gives its frame.
fn by(wave: &Wave, k: impl Fn(usize) -> f64) -> Vec<i16> {
    let turned = wave.pcm.iter().enumerate().map(|(i, s)| {
        let v = (f64::from(*s) * k(i / 2)).round();
        v.clamp(-32768.0, 32767.0) as i16
    });
    turned.collect()
}

#[test]
fn an_edit_in_pieces_is_the_edit_in_one_go() {
    let frames = PIECE + 1234;
    let w = noise(frames);
    let of = |edit| apply(&w, &edit).unwrap().pcm;

    // Four seconds of ramp, 32,000 frames, over more than one piece.
    let n = 32_000;
    let up = by(&w, |f| if f < n { f as f64 / n as f64 } else { 1.0 });
    assert!(of(Edit::FadeIn { ms: 4000.0 }) == up);
    let down = by(&w, |f| {
        if f >= frames - n {
            (frames - 1 - f) as f64 / n as f64
        } else {
            1.0
        }
    });
    assert!(of(Edit::FadeOut { ms: 4000.0 }) == down);
    let k = 10f64.powf(7.5 / 20.0);
    assert!(of(Edit::Gain { db: 7.5 }) == by(&w, |_| k));
    let quiet = by(&w, |f| f64::from(!(800..24_000).contains(&f)));
    let hush = Edit::Silence {
        start_ms: 100.0,
        end_ms: 3000.0,
    };
    assert!(of(hush) == quiet);
    let trim = Edit::Trim {
        start_ms: 100.0,
        end_ms: Some(4100.0),
    };
    assert!(of(trim) == w.pcm[1600..65_600]);

    let l = w.levels();
    for (lufs, db) in [(-30.0, -30.0 - l.lufs), (0.0, -1.0 - l.peak_dbfs)] {
        let k = 10f64.powf(db / 20.0);
        let ceiling_dbfs = -1.0;
        assert!(
            of(Edit::Normalise { lufs, ceiling_dbfs }) == by(&w, |_| k),
            "{lufs}"
        );
    }
}

#[test]
fn a_piece_is_a_little_of_an_edit() {
    let w = noise(10 * PIECE);
    let normalise = Edit::Normalise {
        lufs: -20.0,
        ceiling_dbfs: -1.0,
    };
    let edits = vec![normalise, Edit::Gain { db: -1.0 }];
    let mut editing = Editing::new(w.clone(), edits.clone());
    let mut pieces = 1;
    while !editing.step().unwrap() {
        pieces += 1;
    }
    // 20 pieces of samples measured, 20 brought to the level, 20 turned down.
    assert!(pieces >= 60, "{pieces}");
    assert!(editing.finish() == render(&w, &edits).unwrap());
}
