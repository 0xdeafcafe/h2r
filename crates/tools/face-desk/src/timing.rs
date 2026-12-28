//! A performance laid over a line that is said at another pace.

use mocap::face::{Channel, Sample, Tracks};
use sound_edit::words::Word;

/// When each part of one saying is in the other: pairs of a tick of mine and
/// a tick of theirs, both rising, from the start of both to the end of both.
/// Said with the same words, each word goes to its own. Else what was said
/// from first to last goes over the other's.
pub fn timed(mine: &[Word], theirs: &[Word], ticks: [usize; 2]) -> Vec<[f64; 2]> {
    let ends = [ticks[0] as f64, ticks[1] as f64];
    let mut out = vec![[0.0, 0.0]];
    let mut push = |pair: [f64; 2]| {
        let last = out[out.len() - 1];
        if pair[0] > last[0] + 0.25 && pair[1] > last[1] + 0.25 && pair[0] < ends[0] - 0.25 && pair[1] < ends[1] - 0.25 {
            out.push(pair);
        }
    };
    let same = mine.len() == theirs.len() && mine.iter().zip(theirs).all(|(a, b)| bare(&a.text) == bare(&b.text));
    if same {
        for (a, b) in mine.iter().zip(theirs) {
            push([a.from, b.from]);
            push([a.to, b.to]);
        }
    } else if let (Some(a), Some(b), Some(c), Some(d)) = (mine.first(), theirs.first(), mine.last(), theirs.last()) {
        push([a.from, b.from]);
        push([c.to, d.to]);
    }
    out.push(ends);
    out
}

fn bare(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// `tracks` over `ticks` of the other saying, by the pairs of [`timed`].
pub fn fit_to(tracks: &Tracks, pairs: &[[f64; 2]], ticks: usize) -> Tracks {
    let samples = (0..ticks).map(|tick| at(tracks, mine(pairs, tick as f64))).collect();
    Tracks { start: 0.0, samples }
}

/// The tick of mine at `theirs`.
fn mine(pairs: &[[f64; 2]], theirs: f64) -> f64 {
    let Some(n) = pairs.windows(2).position(|p| theirs < p[1][1]) else {
        return pairs.last().map_or(theirs, |p| p[0]);
    };
    let [a, b] = [pairs[n], pairs[n + 1]];
    a[0] + (theirs - a[1]) / (b[1] - a[1]).max(1e-6) * (b[0] - a[0])
}

fn at(tracks: &Tracks, tick: f64) -> Sample {
    let last = tracks.samples.len().saturating_sub(1);
    let at = tick.clamp(0.0, last as f64);
    let (a, part) = (at as usize, at.fract() as f32);
    let (Some(first), Some(next)) = (tracks.samples.get(a), tracks.samples.get((a + 1).min(last))) else { return Sample::default() };
    let mut out = if part < 0.5 { first.clone() } else { next.clone() };
    out.guessed = first.guessed | next.guessed;
    // Shut lips and a blink are there or not: half of one is neither.
    for channel in Channel::ALL.into_iter().filter(|c| !matches!(c, Channel::Closed | Channel::LeftBlink | Channel::RightBlink)) {
        let (x, y) = (first.track.get(channel), next.track.get(channel));
        out.track.set(channel, x + (y - x) * part);
    }
    if out.track.get(Channel::Closed) >= 1.0 {
        out.track.set(Channel::Open, 0.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, from: f64, to: f64) -> Word {
        Word { text: text.to_owned(), from, to, heard: true, pieces: Vec::new() }
    }

    fn ramp(ticks: usize) -> Tracks {
        let one = |t: usize| {
            let mut s = Sample::default();
            s.track.set(Channel::Open, t as f32 / 100.0);
            s
        };
        Tracks { start: 0.0, samples: (0..ticks).map(one).collect() }
    }

    #[test]
    fn a_word_goes_to_the_same_word() {
        let mine = [word("Get", 10.0, 20.0), word("down!", 30.0, 40.0)];
        let theirs = [word("get", 5.0, 10.0), word("Down", 12.0, 32.0)];
        let pairs = timed(&mine, &theirs, [50, 40]);
        let fitted = fit_to(&ramp(50), &pairs, 40);
        assert_eq!(fitted.samples.len(), 40);
        for (theirs, mine) in [(5, 0.10), (12, 0.30), (22, 0.35), (32, 0.40)] {
            let open = fitted.samples[theirs].track.get(Channel::Open);
            assert!((open - mine).abs() < 0.002, "{theirs}: {open}");
        }
    }

    #[test]
    fn other_words_go_first_to_last() {
        let pairs = timed(&[word("a", 10.0, 20.0)], &[word("b", 5.0, 8.0), word("c", 9.0, 25.0)], [30, 30]);
        assert_eq!(pairs, [[0.0, 0.0], [10.0, 5.0], [20.0, 25.0], [30.0, 30.0]]);
    }

    #[test]
    fn nothing_said_is_as_it_was_or_stretched() {
        assert_eq!(fit_to(&ramp(20), &timed(&[], &[], [20, 20]), 20), ramp(20));
        assert_eq!(fit_to(&ramp(20), &timed(&[], &[], [20, 45]), 45).samples.len(), 45);
    }
}
