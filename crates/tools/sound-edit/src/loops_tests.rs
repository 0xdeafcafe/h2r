//! Loop crossfades over invented clips (no game data): 1000 Hz, so a frame
//! is a millisecond.
use super::*;

/// A 20 Hz sine of 1000 frames: 50 frames a period, so frame 800 starts a
/// period just as frame 0 does.
fn sine() -> Wave {
    Wave {
        channels: 1,
        rate: 1000,
        pcm: (0..1000)
            .map(|i| (10000.0 * (std::f64::consts::TAU * f64::from(i) / 50.0).sin()).round() as i16)
            .collect(),
    }
}

#[test]
fn the_loop_is_the_crossfade_shorter_and_keeps_the_middle() {
    let w = sine();
    let out = loop_crossfade(&w, 200.0).unwrap();
    assert_eq!((out.channels, out.rate, out.frames()), (1, 1000, 800));
    assert_eq!(out.pcm[200..], w.pcm[200..800]);
}

#[test]
fn the_seam_continues_the_waveform() {
    let w = sine();
    let out = loop_crossfade(&w, 200.0).unwrap();
    // Played end to start, out[0] follows out[799] (source frame 799), so it
    // should be close to source frame 800.
    assert!(
        (i32::from(out.pcm[0]) - i32::from(w.pcm[800])).abs() <= 200,
        "{} vs {}",
        out.pcm[0],
        w.pcm[800]
    );
    // And the step across the seam is no bigger than the sine's own steps.
    let step = (i32::from(out.pcm[0]) - i32::from(out.pcm[799])).abs();
    let largest = w
        .pcm
        .windows(2)
        .map(|p| (i32::from(p[1]) - i32::from(p[0])).abs())
        .max()
        .unwrap();
    assert!(step <= largest + 200, "{step} vs {largest}");
}

#[test]
fn the_fade_runs_from_the_tail_to_the_head() {
    // Head 1000, tail -1000 (half that on the right). The first frame is
    // almost all tail (cos of a small angle), the last almost all head.
    let mut pcm = Vec::new();
    for f in 0..100 {
        let v: i16 = if f < 50 { 1000 } else { -1000 };
        pcm.extend([v, v / 2]);
    }
    let w = Wave {
        channels: 2,
        rate: 1000,
        pcm,
    };
    let out = loop_crossfade(&w, 20.0).unwrap();
    assert_eq!(out.frames(), 80);
    assert!(
        out.pcm[0] < -950 && out.pcm[1] < -470,
        "{:?}",
        &out.pcm[..2]
    );
    assert!(
        out.pcm[38] > 950 && out.pcm[39] > 470,
        "{:?}",
        &out.pcm[38..40]
    );
    assert_eq!(out.pcm[40..], w.pcm[40..160]);
}

#[test]
fn no_crossfade_leaves_the_clip() {
    let w = sine();
    assert_eq!(loop_crossfade(&w, 0.0).unwrap(), w);
    assert_eq!(loop_crossfade(&w, 0.4).unwrap(), w);
}

#[test]
fn bad_crossfades_are_refused() {
    let w = sine();
    assert!(loop_crossfade(&w, -1.0).is_err());
    assert!(loop_crossfade(&w, f64::NAN).is_err());
    assert!(loop_crossfade(&w, f64::INFINITY).is_err());
    assert!(loop_crossfade(&w, 500.0).is_ok());
    let e = loop_crossfade(&w, 501.0).unwrap_err();
    assert_eq!(e, "a crossfade of 501 ms is over half the clip");
    assert!(loop_crossfade(&w, 1e300).is_err());
}

#[test]
fn repeat_plays_the_clip_back_to_back() {
    let w = Wave {
        channels: 2,
        rate: 1000,
        pcm: vec![1, -1, 2, -2],
    };
    let r = repeat(&w, 3);
    assert_eq!((r.channels, r.rate), (2, 1000));
    assert_eq!(r.pcm, vec![1, -1, 2, -2, 1, -1, 2, -2, 1, -1, 2, -2]);
    assert_eq!(repeat(&w, 1), w);
    assert!(repeat(&w, 0).pcm.is_empty());
}
