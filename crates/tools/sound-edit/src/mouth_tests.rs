//! Mouth shapes from invented voices: a buzz through the resonances of a
//! vowel (no game data).

use super::*;
use key_curves::mouth::Amounts;

const RATE: u32 = 22_050;
const TICK: usize = (RATE / HZ) as usize;

/// A resonance `(Hz, width in Hz)` over `x`.
fn ring(x: &[f64], (at, width): (f64, f64)) -> Vec<f64> {
    let rate = f64::from(RATE);
    let c = (-PI * width / rate).exp();
    let (a, b) = (2.0 * c * (TAU * at / rate).cos(), -c * c);
    let (mut p, mut q) = (0.0, 0.0);
    x.iter()
        .map(|v| {
            let y = (1.0 - a - b) * v + a * p + b * q;
            (p, q) = (y, p);
            y
        })
        .collect()
}

/// `ticks` ticks of a voice at `pitch` Hz.
fn voice(pitch: f64, ticks: usize, rings: &[(f64, f64)]) -> Vec<f64> {
    let (mut phase, mut push) = (0.0, 0.0);
    let buzz: Vec<f64> = (0..ticks * TICK)
        .map(|_| {
            phase += pitch / f64::from(RATE);
            let beat = phase >= 1.0;
            if beat {
                phase -= 1.0;
            }
            push = 0.95 * push + f64::from(u8::from(beat));
            push
        })
        .collect();
    level(rings.iter().fold(buzz, |x, r| ring(&x, *r)), 0.5)
}

fn level(x: Vec<f64>, to: f64) -> Vec<f64> {
    let most = x.iter().fold(0.0, |m: f64, v| m.max(v.abs()));
    x.into_iter().map(|v| v * to / most).collect()
}

fn noise(ticks: usize) -> Vec<f64> {
    let mut s = 7_u32;
    let one = |_| {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(s >> 16) / 32768.0 - 1.0
    };
    (0..ticks * TICK).map(one).collect()
}

fn wave(parts: &[Vec<f64>]) -> Wave {
    let pcm = parts.iter().flatten();
    Wave {
        channels: 1,
        rate: RATE,
        pcm: pcm.map(|v| (v * 32000.0) as i16).collect(),
    }
}

fn still(ticks: usize) -> Vec<f64> {
    vec![0.0; ticks * TICK]
}

const AH: [(f64, f64); 3] = [(750.0, 90.0), (1200.0, 110.0), (2600.0, 160.0)];
const EE: [(f64, f64); 3] = [(290.0, 60.0), (2300.0, 120.0), (3000.0, 170.0)];
const OO: [(f64, f64); 3] = [(320.0, 60.0), (850.0, 90.0), (2300.0, 160.0)];

fn most(weights: &Amounts) -> Shape {
    let most = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1));
    most.unwrap().0
}

#[test]
fn a_vowel_is_told_by_its_resonances_whoever_says_it() {
    for pitch in [110.0, 220.0] {
        for (rings, shape) in [(AH, Shape::Open), (EE, Shape::Wide), (OO, Shape::Round)] {
            let line = wave(&[still(4), voice(pitch, 12, &rings), still(4)]);
            let heard = hear(&line, 20, &Options::default()).unwrap();
            assert_eq!(heard.method, "shapes");
            let middle = heard.keys.weights_at(10.0);
            assert_eq!(most(&middle), shape, "{pitch} Hz: {:?}", heard.keys);
            assert!(middle.get(shape) > 0.5, "{pitch} Hz: {middle:?}");
            // Quiet before and after.
            assert!(heard.keys.weights_at(1.0).sum() < 0.1);
            assert!(heard.keys.weights_at(19.0).sum() < 0.1);
        }
    }
}

#[test]
fn lips_press_before_a_voice_starts() {
    let line = wave(&[still(4), voice(110.0, 8, &AH)]);
    let heard = hear(&line, 12, &Options::default()).unwrap();
    assert_eq!(heard.classes[3], Class::Closure);
    let shut = heard.keys.weights_at(3.0);
    assert_eq!(most(&shut), Shape::Closed);
    assert!(shut.jaw(&Amounts::JAW) < 0.1);
    assert_eq!(most(&heard.keys.weights_at(7.0)), Shape::Open);
}

#[test]
fn an_even_hiss_is_teeth_on_a_lip_and_a_high_one_is_not() {
    let even = level(noise(8), 0.5);
    // A steep cut of what is low: each sample less the ones before it.
    let cut = |x: &[f64]| x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
    let mut high = noise(9);
    for _ in 0..6 {
        high = cut(&high);
    }
    let high = level(high, 0.5);
    let at = |x: Vec<f64>| {
        let heard = hear(&wave(&[x]), 8, &Options::default()).unwrap();
        assert_eq!(heard.classes[4], Class::Fricative);
        heard.keys.weights_at(4.0)
    };
    assert_eq!(most(&at(even)), Shape::Teeth);
    let s = at(high);
    assert_eq!(most(&s), Shape::Wide);
    assert!(s.jaw(&Amounts::JAW) < 0.2, "{s:?}");
}

#[test]
fn what_cannot_be_told_is_left_to_loudness_or_silence() {
    // Too few samples a second for shapes.
    let mut slow = wave(&[voice(110.0, 8, &AH)]);
    slow.rate = 7000;
    let heard = hear(&slow, 8, &Options::default()).unwrap();
    assert_eq!(heard.method, "energy");
    let shapes: Vec<Shape> = heard.keys.iter().map(|(s, _)| s).collect();
    assert_eq!(shapes, [Shape::Open]);
    // No sound is no shapes: a closed mouth.
    let heard = hear(&wave(&[still(5)]), 5, &Options::default()).unwrap();
    assert!(heard.keys.is_empty());
    assert_eq!(heard.classes, [Class::Silence; 5]);
    let wild = Options {
        tolerance: 2.0,
        ..Options::default()
    };
    assert!(hear(&slow, 8, &wild).unwrap_err().contains("tolerance"));
    assert!(hear(&slow, 0, &Options::default()).is_err());
}

#[test]
fn a_sounds_file_holds_bytes_or_keys() {
    use crate::{Mouth, SoundDoc};
    let old = SoundDoc::from_yaml("mouth: [0, 128, 255]\n").unwrap();
    assert_eq!(old.mouth, Mouth::Bytes(vec![0, 128, 255]));
    // Bytes are the game's own, however long the line is.
    assert_eq!(old.mouth.bytes(9), [0, 128, 255]);
    let text = "mouth:\n  open:\n    keys:\n    - {at: 0, value: 0}\n    - {at: 2, value: 1}\n  closed: 0\n";
    let new = SoundDoc::from_yaml(text).unwrap();
    assert_eq!(new.mouth.bytes(4), [0, 128, 255, 255]);
    assert_eq!(SoundDoc::from_yaml(&new.to_yaml()).unwrap(), new);
    // A closed mouth is not an unvoiced line.
    let shut = SoundDoc::from_yaml("mouth: {}\n").unwrap();
    assert_eq!(shut.mouth.bytes(3), [0, 0, 0]);
    assert!(!shut.mouth.is_none() && SoundDoc::default().mouth.is_none());
    assert_eq!(SoundDoc::from_yaml(&shut.to_yaml()).unwrap(), shut);
    let wrong = SoundDoc::from_yaml("mouth: {opne: 1}\n").unwrap_err();
    assert!(wrong.contains("opne"), "{wrong}");
}
