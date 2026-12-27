//! Words over invented classes and tones (no game data).
use std::f64::consts::TAU;

use super::*;

fn classes(parts: &[(Class, usize)]) -> Vec<Class> {
    let each = parts.iter().flat_map(|(class, ticks)| vec![*class; *ticks]);
    each.collect()
}

fn laid(text: &str, parts: &[(Class, usize)]) -> Vec<Word> {
    let classes = classes(parts);
    lay(text, &classes, &vec![255; classes.len()]).unwrap()
}

/// Two bursts of a voice with nothing round them.
const TWO: [(Class, usize); 5] = [
    (Class::Silence, 5),
    (Class::Vowel, 10),
    (Class::Silence, 6),
    (Class::Vowel, 10),
    (Class::Silence, 5),
];

fn letters(word: &str) -> Vec<String> {
    spell(word).into_iter().map(|s| s.letters).collect()
}

#[test]
fn a_word_is_taken_apart_as_it_is_spelt() {
    assert_eq!(letters("Cortana?"), ["c", "or", "t", "a", "n", "a"]);
    assert_eq!(letters("looking"), ["l", "oo", "k", "i", "ng"]);
    assert_eq!(letters("all"), ["a", "ll"], "a letter twice is said once");
    assert_eq!(letters("gone"), ["g", "o", "ne"], "and this e is not");
    assert_eq!(letters("the"), ["th", "e"]);
    assert_eq!(letters("343"), ["3", "4", "3"]);
    assert_eq!(spell("yes")[0].kind, Kind::Voiced);
    assert_eq!(spell("my")[1].kind, Kind::Vowel);
    let words: Vec<&str> = split("Oh - \"no\" ...").collect();
    assert_eq!(words, ["Oh", "\"no\""]);
}

#[test]
fn a_longer_spelling_comes_before_a_shorter() {
    let long = SPELT.map(|s| s.0.len());
    assert!(long.is_sorted_by(|a, b| a >= b), "{long:?}");
}

#[test]
fn each_word_goes_where_something_is_said() {
    let words = laid("one two", &TWO);
    assert_eq!((words[0].from, words[0].to), (5.0, 15.0));
    // A "t" starts in the silence before its burst.
    assert!((19.0..=21.0).contains(&words[1].from), "{words:?}");
    assert_eq!(words[1].to, 31.0);
    for word in &words {
        assert!(word.heard);
        assert_eq!(word.from, word.pieces[0].from);
        assert_eq!(word.to, word.pieces.last().unwrap().to);
        assert!(word.pieces.windows(2).all(|p| p[0].to == p[1].from));
    }
}

#[test]
fn a_word_with_nothing_said_there_is_not_heard() {
    let words = laid(
        "a a a a a a a a",
        &[(Class::Vowel, 4), (Class::Silence, 26)],
    );
    let heard = words.iter().filter(|w| w.heard).count();
    assert!(
        (1..=4).contains(&heard),
        "{heard} of 8 on 4 ticks of a voice"
    );
}

#[test]
fn more_sounds_than_ticks_are_refused_and_no_words_are_none() {
    assert!(lay("a a a", &[Class::Vowel; 2], &[255; 2]).is_err());
    assert_eq!(lay("...", &[Class::Vowel; 2], &[255; 2]), Ok(Vec::new()));
}

#[test]
fn a_tone_after_a_silence_is_where_the_word_is() {
    let rate = 22_050;
    let voice = |f: usize| (TAU * 150.0 * f as f64 / f64::from(rate)).sin() * 12_000.0;
    let quiet = rate as usize;
    let pcm = (0..2 * quiet).map(|f| if f < quiet { 0 } else { voice(f) as i16 });
    let wave = Wave {
        channels: 1,
        rate,
        pcm: pcm.collect(),
    };
    let words = fit(&wave, 60, "Now.").unwrap();
    assert_eq!(
        words,
        fit(&wave, 60, "Now.").unwrap(),
        "the same every time"
    );
    assert_eq!(words.len(), 1);
    assert!(
        (29.0..=31.0).contains(&words[0].from) && words[0].heard,
        "{words:?}"
    );
}

#[test]
fn a_word_takes_its_shapes_with_it_and_stops_at_the_next() {
    let mut words = laid("one two", &TWO);
    let was = words[0].clone();
    place(&mut words, 0, 2.0, 12.0, 36.0).unwrap();
    let moved = |p: &Piece| (p.from - 3.0, p.to - 3.0);
    let now: Vec<(f64, f64)> = words[0].pieces.iter().map(|p| (p.from, p.to)).collect();
    assert_eq!(now, was.pieces.iter().map(moved).collect::<Vec<_>>());
    place(&mut words, 0, 100.0, 110.0, 36.0).unwrap();
    assert_eq!(
        (words[0].to, words[0].to - words[0].from),
        (words[1].from, 10.0)
    );
    place(&mut words, 0, 4.0, 9.0, 36.0).unwrap();
    let half = 4.0 + (was.pieces[0].to - was.pieces[0].from) * 0.5;
    assert!((words[0].pieces[0].to - half).abs() < 1e-9);
    assert_eq!(words[0].pieces.last().unwrap().to, 9.0);
    assert!(place(&mut words, 9, 0.0, 1.0, 36.0).is_err());
}

#[test]
fn a_shape_is_made_longer_from_the_one_beside_it() {
    let mut words = laid("one two", &TWO);
    let word = &mut words[0];
    place_piece(word, 0, 0.0, 7.0).unwrap();
    assert_eq!(
        (word.pieces[0].from, word.pieces[0].to),
        (5.0, 7.0),
        "the word starts where it did"
    );
    assert_eq!(word.pieces[1].from, 7.0);
    place_piece(word, 0, 5.0, 90.0).unwrap();
    assert_eq!(
        word.pieces[0].to,
        word.to - LEAST,
        "and leaves the other something"
    );
}

#[test]
fn the_jaw_is_open_as_far_as_the_shapes_open_it() {
    let piece = Piece {
        letters: "a".into(),
        shape: Shape::Open,
        much: 1.0,
        from: 2.0,
        to: 6.0,
    };
    let word = Word {
        text: "a".into(),
        from: 2.0,
        to: 6.0,
        heard: true,
        pieces: vec![piece],
    };
    let drawn = curve(&[word], 8, &Amounts::JAW);
    assert_eq!(drawn, [0, 0, 128, 255, 255, 255, 128, 0]);
}

#[test]
fn a_finish_of_nothing_changes_nothing() {
    let all: Vec<u8> = (0..=255).chain((0..=255).rev()).collect();
    assert_eq!(finish(&all, 1.0, 0.0).unwrap(), all);
    assert_eq!(finish(&[100, 200], 2.0, 0.0).unwrap(), [200, 255]);
    // Half as much of the last one is kept on the way up.
    assert_eq!(finish(&[200, 0], 1.0, 0.5).unwrap(), [150, 75]);
    assert!(finish(&[1], 5.0, 0.0).is_err() && finish(&[1], 1.0, 1.0).is_err());
}

#[test]
fn the_sentence_round_a_word_ends_where_it_is_written_to() {
    let words = laid("Oh? What is it", &[(Class::Vowel, 40)]);
    assert_eq!([sentence(&words, 0), sentence(&words, 2)], [0..1, 1..4]);
    assert_eq!(at(&words, words[2].from), Some(2));
    assert_eq!(at(&words, -1.0), None);
}

#[test]
fn a_lines_mouth_has_the_shapes_of_its_words() {
    // Silence, a tone, silence: a word with an "oo" in it.
    let tone = |i: usize| (f64::from(i as u32) * TAU * 220.0 / 22_050.0).sin() * 12_000.0;
    let voiced = |i: usize| (11_025..22_050).contains(&i);
    let wave = Wave {
        channels: 1,
        rate: 22_050,
        pcm: (0..33_075)
            .map(|i| if voiced(i) { tone(i) as i16 } else { 0 })
            .collect(),
    };
    let ticks = 45;
    let keys = mouth(&wave, ticks, "moon").unwrap();
    let most = |shape: Shape| {
        let at = (0..ticks).map(|t| keys.weights_at(t as f64).get(shape));
        at.fold(0.0, f64::max)
    };
    assert!(most(Shape::Round) > 0.3, "round {}", most(Shape::Round));
    assert_eq!(most(Shape::Teeth), 0.0, "nothing in the word needs them");
    // It is the curve of the same words, within a tick's rounding.
    let words = fit(&wave, ticks, "moon").unwrap();
    let (drawn, kept) = (curve(&words, ticks, &Amounts::JAW), keys.bytes(ticks, &Amounts::JAW));
    for (t, (a, b)) in drawn.iter().zip(&kept).enumerate() {
        assert!(a.abs_diff(*b) <= 12, "tick {t}: {a} drawn, {b} kept");
    }
    assert!(mouth(&wave, ticks, "...").is_err());
    assert!(mouth(&wave, 2, "a line far too long for it").is_err());
}
