//! Streams into a headless sink (no game data).
use audio::sink::NullSink;

use super::*;

/// Its place as its sound, once through or round `[0, 1000)`.
struct Count {
    rate: u32,
    at: u64,
    end: u64,
    round: bool,
}

impl Source for Count {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn pull(&mut self, out: &mut [f32]) -> usize {
        if self.at >= self.end && self.round {
            self.at = 0;
        }
        let n = (out.len() / 2).min((self.end - self.at) as usize);
        for (i, frame) in out.as_chunks_mut::<2>().0[..n].iter_mut().enumerate() {
            *frame = [(self.at + i as u64) as f32 / 10_000.0; 2];
        }
        self.at += n as u64;
        n
    }

    fn at(&self) -> u64 {
        if self.round && self.at >= self.end { 0 } else { self.at }
    }
}

fn count(rate: u32, end: u64, round: bool) -> Box<dyn Source> {
    Box::new(Count { rate, at: 0, end, round })
}

/// Everything `s` plays, as left and right.
fn all(s: &mut Streaming, most: usize) -> Vec<Frame> {
    std::iter::from_fn(|| s.next()).take(most).collect()
}

#[test]
fn at_the_sinks_rate_every_frame_is_as_it_was() {
    let mut s = Streaming::new(count(48_000, 1_000, false), 48_000);
    let heard = all(&mut s, 5_000);
    assert_eq!(heard.len(), 1_000);
    assert!(s.done());
    for (i, f) in heard.iter().enumerate() {
        assert_eq!((f.place, f.sides), (i as u64, [i as f32 / 10_000.0; 2]));
    }
}

#[test]
fn another_rate_takes_as_long_and_sounds_the_same() {
    for (rate, frames) in [(24_000, 2_000), (96_000, 500)] {
        let mut s = Streaming::new(count(rate, 1_000, false), 48_000);
        let heard = all(&mut s, 5_000);
        assert!(heard.len().abs_diff(frames) <= 1, "{}", heard.len());
        // A ramp stays one, away from its ends.
        let step = f64::from(rate) / 48_000.0;
        for (i, f) in heard.iter().enumerate().take(frames - 60).skip(60) {
            let want = i as f64 * step / 10_000.0;
            assert!((f64::from(f.sides[0]) - want).abs() < 2e-4, "{i}: {} {want}", f.sides[0]);
        }
    }
}

#[test]
fn the_place_heard_is_what_the_sink_has_let_go_of() {
    let mut sink = NullSink::new(48_000, 1 << 15);
    let mut s = Streaming::new(count(48_000, 1_000, true), 48_000);
    s.feed(&mut sink);
    assert_eq!(s.position(&sink), 0);
    sink.advance(900);
    assert_eq!(s.position(&sink), 900);
    s.feed(&mut sink);
    // Round again: the place goes back with it.
    sink.advance(300);
    assert_eq!(s.position(&sink), 200);
    assert!(!s.done());
}
