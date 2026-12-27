//! Where the words of a line are said, and the shapes a mouth makes for
//! them (docs/tools/anim-edit/animation-documents.md, "A line's words").
//! It is our own method and a start for a hand to finish.
//!
//! [`fit`] takes a word apart by its spelling, as English is read, into
//! pieces that each have a shape. [`lipsync::auto`] says which ticks of the
//! audio are a voice, a hiss or nothing. The pieces are then laid over the
//! ticks in order, a vowel on a voice and an "s" on a hiss, each about as
//! long as its kind usually is, with nothing said between words where it
//! pays. The cheapest such laying is the answer, so the same line gives the
//! same words every time.
//!
//! [`curve`] is how far the shapes open the jaw, which is all the game
//! keeps of a mouth. Times are in ticks, [`HZ`](lipsync::HZ) a second.

pub use key_curves::mouth::{Amounts, MouthKeys, Shape};
use key_curves::{Curve, Keyed};
use serde::{Deserialize, Serialize};

use crate::Wave;
use crate::lipsync::{self, AutoOptions, Class};

/// A part of a word with one shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    /// The letters it is said for.
    pub letters: String,
    pub shape: Shape,
    /// How much of the shape there is, 0 to 1.
    pub much: f64,
    pub from: f64,
    pub to: f64,
}

/// A word where it is said. Its pieces follow one another from its start
/// to its end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    /// As it is written, with what is written against it.
    pub text: String,
    pub from: f64,
    pub to: f64,
    /// Something is said where it was put. A word a person put there is
    /// heard.
    pub heard: bool,
    pub pieces: Vec<Piece>,
}

/// What a piece sounds like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Vowel,
    /// "l", "m", "n", "r", "w": a voice through a mouth that is nearly shut.
    Voiced,
    /// "s", "f", "sh".
    Hiss,
    /// "b", "d", "k", "p", "t": a moment of nothing, then a burst.
    Stop,
}

const KINDS: usize = 4;

impl Kind {
    /// What a tick of `class` costs a piece of this kind.
    fn cost(self, class: Class) -> f64 {
        let [silence, vowel, hiss, shut] = match self {
            Kind::Vowel => [1.5, 0.0, 0.8, 1.5],
            Kind::Voiced => [0.8, 0.0, 0.7, 0.8],
            Kind::Hiss => [0.7, 0.6, 0.0, 0.7],
            Kind::Stop => [0.1, 0.4, 0.3, 0.0],
        };
        match class {
            Class::Silence => silence,
            Class::Vowel => vowel,
            Class::Fricative => hiss,
            Class::Closure => shut,
        }
    }

    /// How long it is beside the others.
    fn weight(self) -> f64 {
        match self {
            Kind::Vowel => 1.6,
            Kind::Voiced => 0.8,
            Kind::Hiss => 1.0,
            Kind::Stop => 0.7,
        }
    }
}

/// What a tick between two words costs.
fn between(class: Class) -> f64 {
    match class {
        Class::Silence => 0.0,
        Class::Closure => 0.1,
        Class::Vowel | Class::Fricative => 1.0,
    }
}

/// What it costs a piece to be `ticks` long and not `usual`.
fn stretched(ticks: f64, usual: f64) -> f64 {
    let off = (ticks / usual).ln();
    0.6 * off * off
}

/// Letters, what they sound like, their shape and how much of it, the
/// longest first.
const SPELT: [(&str, Kind, Shape, f64); 68] = [
    ("eigh", Kind::Vowel, Shape::Wide, 0.9),
    ("ough", Kind::Vowel, Shape::Round, 1.0),
    ("augh", Kind::Vowel, Shape::Open, 0.9),
    ("igh", Kind::Vowel, Shape::Open, 0.9),
    ("eye", Kind::Vowel, Shape::Open, 0.9),
    ("you", Kind::Vowel, Shape::Round, 1.0),
    ("tch", Kind::Stop, Shape::Round, 0.6),
    ("ee", Kind::Vowel, Shape::Wide, 1.0),
    ("ea", Kind::Vowel, Shape::Wide, 1.0),
    ("ei", Kind::Vowel, Shape::Wide, 0.9),
    ("ie", Kind::Vowel, Shape::Wide, 0.9),
    ("ey", Kind::Vowel, Shape::Wide, 0.9),
    ("ai", Kind::Vowel, Shape::Wide, 0.9),
    ("ay", Kind::Vowel, Shape::Wide, 0.9),
    ("oo", Kind::Vowel, Shape::Round, 1.0),
    ("ou", Kind::Vowel, Shape::Round, 1.0),
    ("ow", Kind::Vowel, Shape::Round, 1.0),
    ("oa", Kind::Vowel, Shape::Round, 1.0),
    ("oe", Kind::Vowel, Shape::Round, 1.0),
    ("oi", Kind::Vowel, Shape::Round, 1.0),
    ("oy", Kind::Vowel, Shape::Round, 1.0),
    ("ew", Kind::Vowel, Shape::Round, 1.0),
    ("ue", Kind::Vowel, Shape::Round, 1.0),
    ("ui", Kind::Vowel, Shape::Round, 1.0),
    ("or", Kind::Vowel, Shape::Round, 1.0),
    ("er", Kind::Vowel, Shape::Round, 0.6),
    ("ir", Kind::Vowel, Shape::Round, 0.6),
    ("ur", Kind::Vowel, Shape::Round, 0.6),
    ("ar", Kind::Vowel, Shape::Open, 1.0),
    ("ah", Kind::Vowel, Shape::Open, 1.0),
    ("au", Kind::Vowel, Shape::Open, 0.9),
    ("aw", Kind::Vowel, Shape::Open, 0.9),
    ("ch", Kind::Hiss, Shape::Round, 0.6),
    ("sh", Kind::Hiss, Shape::Round, 0.6),
    ("th", Kind::Hiss, Shape::Teeth, 0.8),
    ("ph", Kind::Hiss, Shape::Teeth, 1.0),
    ("wh", Kind::Voiced, Shape::Round, 0.8),
    ("ng", Kind::Voiced, Shape::Wide, 0.3),
    ("ck", Kind::Stop, Shape::Wide, 0.3),
    ("qu", Kind::Stop, Shape::Round, 0.8),
    ("kn", Kind::Voiced, Shape::Wide, 0.3),
    ("wr", Kind::Voiced, Shape::Round, 0.6),
    ("a", Kind::Vowel, Shape::Open, 1.0),
    ("e", Kind::Vowel, Shape::Wide, 0.9),
    ("i", Kind::Vowel, Shape::Wide, 0.8),
    ("o", Kind::Vowel, Shape::Round, 1.0),
    ("u", Kind::Vowel, Shape::Round, 0.8),
    ("b", Kind::Stop, Shape::Closed, 1.0),
    ("c", Kind::Stop, Shape::Wide, 0.3),
    ("d", Kind::Stop, Shape::Wide, 0.3),
    ("f", Kind::Hiss, Shape::Teeth, 1.0),
    ("g", Kind::Stop, Shape::Wide, 0.3),
    ("h", Kind::Hiss, Shape::Open, 0.4),
    ("j", Kind::Stop, Shape::Round, 0.6),
    ("k", Kind::Stop, Shape::Wide, 0.3),
    ("l", Kind::Voiced, Shape::Wide, 0.4),
    ("m", Kind::Voiced, Shape::Closed, 1.0),
    ("n", Kind::Voiced, Shape::Wide, 0.3),
    ("p", Kind::Stop, Shape::Closed, 1.0),
    ("q", Kind::Stop, Shape::Round, 0.6),
    ("r", Kind::Voiced, Shape::Round, 0.5),
    ("s", Kind::Hiss, Shape::Wide, 0.4),
    ("t", Kind::Stop, Shape::Wide, 0.3),
    ("v", Kind::Hiss, Shape::Teeth, 1.0),
    ("w", Kind::Voiced, Shape::Round, 0.9),
    ("x", Kind::Hiss, Shape::Wide, 0.4),
    ("y", Kind::Vowel, Shape::Wide, 0.8),
    ("z", Kind::Hiss, Shape::Wide, 0.4),
];

/// A piece before it has a time.
#[derive(Clone, Debug, PartialEq)]
struct Sound {
    letters: String,
    kind: Kind,
    shape: Shape,
    much: f64,
}

/// A word by its spelling. One with nothing to say has no pieces.
fn spell(word: &str) -> Vec<Sound> {
    let letters: Vec<char> = word
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let vowel = |c: &char| "aeiouy".contains(*c);
    let mut out: Vec<Sound> = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        let rest = &letters[at..];
        // The "e" at the end of "gone" is not said.
        let silent = rest == ['e'] && at > 1 && letters[..at - 1].iter().any(vowel);
        if let Some(last) = out
            .last_mut()
            .filter(|_| silent && !vowel(&letters[at - 1]))
        {
            last.letters.push('e');
            break;
        }
        // "ll" is said once.
        if at > 0 && rest[0] == letters[at - 1] && !vowel(&rest[0]) && rest[0].is_alphabetic() {
            if let Some(last) = out.last_mut() {
                last.letters.push(rest[0]);
            }
            at += 1;
            continue;
        }
        let fits = |spelt: &str| {
            spelt.chars().count() <= rest.len() && spelt.chars().zip(rest).all(|(a, b)| a == *b)
        };
        let (count, sound) = match SPELT.iter().find(|s| fits(s.0)) {
            // "yes" starts with one that is hardly a vowel.
            Some(("y", ..)) if at == 0 && rest.len() > 1 => (1, (Kind::Voiced, Shape::Wide, 0.6)),
            Some((spelt, kind, shape, much)) => (spelt.len(), (*kind, *shape, *much)),
            // A number, or a letter English does not have.
            None => (1, (Kind::Vowel, Shape::Open, 0.8)),
        };
        let (kind, shape, much) = sound;
        out.push(Sound {
            letters: rest[..count].iter().collect(),
            kind,
            shape,
            much,
        });
        at += count;
    }
    out
}

/// The words of `text` that are said.
pub fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
}

/// Lay the words of `text` over `ticks` ticks of `wave`. Refused when there
/// are more sounds in them than ticks.
pub fn fit(wave: &Wave, ticks: usize, text: &str) -> Result<Vec<Word>, String> {
    let listen = AutoOptions {
        gain: 1.0,
        smoothing: 0.0,
        phonemes: true,
    };
    let heard = lipsync::auto(wave, ticks, &listen)?;
    lay(text, &heard.classes, &heard.curve)
}

/// The cheapest way to say `count` sounds by each tick, the last of them
/// ending there, and how many ticks it took.
struct Row {
    cost: Vec<f64>,
    took: Vec<usize>,
    /// Where the last of the ones before ended, when nothing is said from
    /// there to this tick.
    left: Vec<usize>,
}

impl Row {
    fn new(ticks: usize) -> Self {
        Row {
            cost: vec![f64::INFINITY; ticks + 1],
            took: vec![0; ticks + 1],
            left: (0..=ticks).collect(),
        }
    }

    /// Let nothing be said after it for as long as that is cheaper.
    fn wait(&mut self, classes: &[Class]) {
        for t in 1..self.cost.len() {
            let on = self.cost[t - 1] + between(classes[t - 1]);
            if on < self.cost[t] {
                self.cost[t] = on;
                self.left[t] = self.left[t - 1];
            }
        }
    }
}

fn lay(text: &str, classes: &[Class], loud: &[u8]) -> Result<Vec<Word>, String> {
    let words: Vec<(&str, Vec<Sound>)> = split(text).map(|w| (w, spell(w))).collect();
    // Each sound, and whether it starts a word.
    let sounds: Vec<(&Sound, bool)> = words
        .iter()
        .flat_map(|(_, s)| s.iter().enumerate().map(|(i, s)| (s, i == 0)))
        .collect();
    let ticks = classes.len();
    if sounds.is_empty() {
        return Ok(Vec::new());
    }
    if sounds.len() > ticks {
        return Err("There are more words here than the sound has time for".into());
    }
    let said = classes.iter().filter(|c| **c != Class::Silence).count();
    let weight: f64 = sounds.iter().map(|(s, _)| s.kind.weight()).sum();
    let scale = said.max(sounds.len()) as f64 / weight;
    // What the ticks up to each one cost a kind, added up.
    let sums: [Vec<f64>; KINDS] = [Kind::Vowel, Kind::Voiced, Kind::Hiss, Kind::Stop].map(|kind| {
        let mut sum = 0.0;
        let each = classes.iter().map(|c| {
            sum += kind.cost(*c);
            sum
        });
        std::iter::once(0.0).chain(each).collect()
    });
    let mut start = Row::new(ticks);
    start.cost[0] = 0.0;
    let mut rows = vec![start];
    for (sound, first) in &sounds {
        let before = rows.last_mut().expect("the start is there");
        if *first {
            before.wait(classes);
        }
        let sums = &sums[sound.kind as usize];
        let usual = (sound.kind.weight() * scale).max(1.0);
        let longest = (usual * 4.0).ceil() as usize;
        let mut row = Row::new(ticks);
        for t in 1..=ticks {
            for took in 1..=longest.min(t) {
                let from = t - took;
                let cost = before.cost[from] + sums[t] - sums[from] + stretched(took as f64, usual);
                if cost < row.cost[t] {
                    (row.cost[t], row.took[t]) = (cost, took);
                }
            }
        }
        rows.push(row);
    }
    let last = rows.last_mut().expect("the start is there");
    last.wait(classes);
    if last.cost[ticks].is_infinite() {
        return Err("The words could not be laid over the sound".into());
    }
    let mut end = last.left[ticks];
    let mut spans = vec![(0, 0); sounds.len()];
    for (i, (_, first)) in sounds.iter().enumerate().rev() {
        let from = end - rows[i + 1].took[end];
        spans[i] = (from, end);
        end = if *first { rows[i].left[from] } else { from };
    }
    let mut spans = spans.into_iter();
    let words = words.into_iter().filter(|(_, sounds)| !sounds.is_empty());
    Ok(words
        .map(|(text, sounds)| word(text, sounds, spans.by_ref(), classes, loud))
        .collect())
}

fn word(
    text: &str,
    sounds: Vec<Sound>,
    spans: impl Iterator<Item = (usize, usize)>,
    classes: &[Class],
    loud: &[u8],
) -> Word {
    let (mut voiced, mut of) = (0, 0);
    let any = sounds.iter().any(|s| s.kind == Kind::Vowel);
    let pieces: Vec<Piece> = sounds
        .into_iter()
        .zip(spans)
        .map(|(s, (from, to))| {
            let own = &classes[from..to];
            if s.kind == Kind::Vowel || !any {
                of += own.len();
                voiced += own.iter().filter(|c| **c != Class::Silence).count();
            }
            // A mouth opens further the louder it is.
            let most = loud[from..to].iter().copied().max().unwrap_or(0);
            let far = match s.kind {
                Kind::Vowel => 0.35 + 0.65 * f64::from(most) / 255.0,
                _ => 1.0,
            };
            Piece {
                letters: s.letters,
                shape: s.shape,
                much: (s.much * far * 100.0).round() / 100.0,
                from: from as f64,
                to: to as f64,
            }
        })
        .collect();
    Word {
        text: text.to_owned(),
        from: pieces.first().map_or(0.0, |p| p.from),
        to: pieces.last().map_or(0.0, |p| p.to),
        heard: voiced * 2 >= of,
        pieces,
    }
}

/// The shortest a piece gets, in ticks.
const LEAST: f64 = 0.25;

/// Put word `i` from `from` to `to`, between the words beside it and before
/// `end`. Its pieces stretch with it. One that stays as long as it was is
/// moved as far as there is room and no further.
pub fn place(words: &mut [Word], i: usize, from: f64, to: f64, end: f64) -> Result<(), String> {
    let low = match i.checked_sub(1) {
        Some(before) => words.get(before).map_or(0.0, |w| w.to),
        None => 0.0,
    };
    let high = words.get(i + 1).map_or(end, |w| w.from);
    let word = words.get_mut(i).ok_or("there is no such word")?;
    let (was, long) = (word.from, word.to - word.from);
    let least = LEAST * word.pieces.len().max(1) as f64;
    if !from.is_finite() || !to.is_finite() {
        return Err("a time is a number".into());
    }
    if high - low < least {
        return Err("there is no room between the words beside it".into());
    }
    let (from, to) = if (to - from - long).abs() < 1e-3 && long <= high - low {
        let from = from.clamp(low, (high - long).max(low));
        (from, from + long)
    } else {
        let from = from.clamp(low, (high - least).max(low));
        (from, to.clamp(from + least, high.max(from + least)))
    };
    let scale = if long > 0.0 { (to - from) / long } else { 1.0 };
    for piece in &mut word.pieces {
        piece.from = from + (piece.from - was) * scale;
        piece.to = from + (piece.to - was) * scale;
    }
    if let Some(last) = word.pieces.last_mut() {
        last.to = to;
    }
    (word.from, word.to, word.heard) = (from, to, true);
    Ok(())
}

/// Put piece `j` of `word` from `from` to `to`. The ones beside it get what
/// it leaves; the word stays as long as it is.
pub fn place_piece(word: &mut Word, j: usize, from: f64, to: f64) -> Result<(), String> {
    let count = word.pieces.len();
    if j >= count {
        return Err("there is no such shape".into());
    }
    if !from.is_finite() || !to.is_finite() {
        return Err("a time is a number".into());
    }
    let low = if j == 0 {
        word.from
    } else {
        word.pieces[j - 1].from + LEAST
    };
    let high = if j + 1 == count {
        word.to
    } else {
        word.pieces[j + 1].to - LEAST
    };
    if high - low < LEAST {
        return Err("there is no room between the shapes beside it".into());
    }
    let from = if j == 0 {
        word.from
    } else {
        from.clamp(low, (high - LEAST).max(low))
    };
    let to = if j + 1 == count {
        word.to
    } else {
        to.clamp(from + LEAST, high.max(from + LEAST))
    };
    (word.pieces[j].from, word.pieces[j].to) = (from, to);
    if j > 0 {
        word.pieces[j - 1].to = from;
    }
    if j + 1 < count {
        word.pieces[j + 1].from = to;
    }
    Ok(())
}

/// The word said at `tick`, or the last one before it.
pub fn at(words: &[Word], tick: f64) -> Option<usize> {
    words.iter().rposition(|w| w.from <= tick)
}

/// The words of the sentence word `i` is in.
pub fn sentence(words: &[Word], i: usize) -> std::ops::Range<usize> {
    let ends = |w: &Word| {
        w.text
            .trim_end_matches(['"', '\'', ')', '\u{201d}', '\u{2019}'])
            .ends_with(['.', '?', '!', '\u{2026}'])
    };
    let i = i.min(words.len());
    let from = words[..i].iter().rposition(ends).map_or(0, |e| e + 1);
    let to = words[i..]
        .iter()
        .position(ends)
        .map_or(words.len(), |e| i + e + 1);
    from..to
}

/// How much of each shape there is at `tick`. One shape turns into the next
/// over a tick.
pub fn shapes_at(words: &[Word], tick: f64) -> Amounts {
    let mut out = Amounts::default();
    for piece in words.iter().flat_map(|w| &w.pieces) {
        let half = 0.5 * (piece.to - piece.from).min(1.0);
        if half <= 0.0 || tick <= piece.from - half || tick >= piece.to + half {
            continue;
        }
        let rises = (tick - (piece.from - half)) / (2.0 * half);
        let falls = (piece.to + half - tick) / (2.0 * half);
        let much = piece.much * rises.min(falls).clamp(0.0, 1.0);
        out.set(piece.shape, (out.get(piece.shape) + much).min(1.0));
    }
    out
}

/// The mouth of a line that says `text`: the shapes of its words where they
/// are said, a key where each comes and goes. Refused when nothing in the
/// text can be said or there is no time for all of it.
pub fn mouth(wave: &Wave, ticks: usize, text: &str) -> Result<MouthKeys, String> {
    let words = fit(wave, ticks, text)?;
    if words.is_empty() {
        return Err("There are no words to shape the mouth by".into());
    }
    let mut drawn = [const { Vec::<f64>::new() }; Shape::ALL.len()];
    for tick in 0..ticks {
        for (shape, much) in shapes_at(&words, tick as f64).iter() {
            drawn[shape as usize].push(much.clamp(0.0, 1.0));
        }
    }
    let mut keys = MouthKeys::default();
    for shape in Shape::ALL {
        let samples = &drawn[shape as usize];
        if samples.iter().any(|w| *w > 0.0) {
            let curve = Curve::from_samples(0.0, 1.0, samples, 0.02).map_err(|e| e.to_string())?;
            keys.set(shape, Keyed::Curve(curve)).map_err(|e| e.to_string())?;
        }
    }
    Ok(keys)
}

/// The game's curve for these words: how far each shape opens the jaw is
/// its part of `jaw`.
pub fn curve(words: &[Word], ticks: usize, jaw: &Amounts) -> Vec<u8> {
    let open = |t: usize| shapes_at(words, t as f64).jaw(jaw);
    (0..ticks)
        .map(|t| (open(t) * 255.0).round() as u8)
        .collect()
}

/// `curve` opened by `gain` and with its corners off: each tick keeps
/// `softer` of the one before on the way down and half that on the way up.
/// A gain of 1 and nothing softer leave it as it is.
pub fn finish(curve: &[u8], gain: f32, softer: f32) -> Result<Vec<u8>, String> {
    if !(0.0..=4.0).contains(&gain) {
        return Err(format!("gain: {gain} is not within 0..=4"));
    }
    if !(0.0..=0.95).contains(&softer) {
        return Err(format!("softer: {softer} is not within 0..=0.95"));
    }
    let (gain, softer) = (f64::from(gain), f64::from(softer));
    let mut last = 0.0;
    let drawn = curve.iter().map(|b| {
        let to = (f64::from(*b) / 255.0 * gain).min(1.0);
        let keep = if to > last { softer * 0.5 } else { softer };
        last = keep * last + (1.0 - keep) * to;
        (last * 255.0).round() as u8
    });
    Ok(drawn.collect())
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
