//! How well a face was seen, and what of a take was guessed.

use mocap::face::{Channel, FaceFrame, Observation, Sample, Tracks};

use crate::HZ;

/// What the camera has to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Mouth,
    Brows,
    Eyes,
}

impl Part {
    pub const ALL: [Self; 3] = [Self::Mouth, Self::Brows, Self::Eyes];

    pub fn words(self) -> &'static str {
        match self {
            Self::Mouth => "Lips and jaw",
            Self::Brows => "Brows",
            Self::Eyes => "Eyes",
        }
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Clear,
    Partly,
    No,
}

impl Seen {
    pub fn words(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Partly => "Partly",
            Self::No => "Not seen",
        }
    }
}

/// How well each of [`Part::ALL`] is seen in `face`. A head turned far away
/// hides half of all of them.
pub fn sight(face: &FaceFrame) -> [Seen; 3] {
    let p = &face.points;
    let turned = face.angles[1].unwrap_or_default().abs();
    let whole = ((1.12 - turned) / 0.46).clamp(0.0, 1.0);
    let least = [
        p.inner_lips.confidence.min(p.outer_lips.confidence),
        p.brows[0].confidence.min(p.brows[1].confidence),
        p.eyes[0].confidence.min(p.eyes[1].confidence),
    ];
    least.map(|seen| match seen * whole {
        c if c >= 0.75 => Seen::Clear,
        c if c >= 0.45 => Seen::Partly,
        _ => Seen::No,
    })
}

/// The light on a face, as its picture has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Good,
    Dark,
    Bright,
}

impl Light {
    pub fn words(self) -> &'static str {
        match self {
            Self::Good => "Good",
            Self::Dark => "Too dark",
            Self::Bright => "Too bright",
        }
    }
}

/// The light in the box `[left, top, width, height]`, parts of a picture that
/// is `size` texels of RGBA.
pub fn light(rgba: &[u8], size: [u32; 2], bounds: [f32; 4]) -> Option<Light> {
    let [w, h] = size.map(|v| v as usize);
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let edge = |at: f32, all: usize| (at.clamp(0.0, 1.0) * all as f32) as usize;
    let (x, y) = (edge(bounds[0], w)..edge(bounds[0] + bounds[2], w), edge(bounds[1], h)..edge(bounds[1] + bounds[3], h));
    let (mut sum, mut count) = (0.0_f64, 0_u32);
    for row in y.step_by(4) {
        for column in x.clone().step_by(4) {
            let at = (row * w + column) * 4;
            sum += 0.2126 * f64::from(rgba[at]) + 0.7152 * f64::from(rgba[at + 1]) + 0.0722 * f64::from(rgba[at + 2]);
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    Some(match sum / f64::from(count) {
        mean if mean < 45.0 => Light::Dark,
        mean if mean > 235.0 => Light::Bright,
        _ => Light::Good,
    })
}

/// Why it was guessed, as far as the camera can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No face was found.
    Gone,
    /// The head was turned far from the camera.
    Turned,
    /// Anything else: a hand, a blur or the dark look the same to it.
    Unsure,
}

impl Why {
    pub fn words(self) -> &'static str {
        match self {
            Self::Gone => "your face was not found",
            Self::Turned => "turned away",
            Self::Unsure => "not seen well",
        }
    }

    /// Said under the picture.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Gone => "Your face was not found here. The mouth is a guess.",
            Self::Turned => "You turned away. Your mouth is a guess.",
            Self::Unsure => "Your mouth was not seen well here. It is a guess.",
        }
    }
}

/// A stretch the camera did not see, `to` after its last tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guess {
    pub from: usize,
    pub to: usize,
    pub why: Why,
}

/// Radians. The lips are half hidden from here on.
const TURNED: f32 = 0.6;

fn turned(face: &FaceFrame) -> bool {
    face.angles[1].is_some_and(|yaw| yaw.abs() >= TURNED)
}

/// The stretches of `tracks` with a guessed mouth, in order. `seen` is the
/// take they come from and `start` the time of their first tick in it.
pub fn guesses(tracks: &Tracks, seen: &[Observation], start: f64) -> Vec<Guess> {
    let mut out: Vec<Guess> = Vec::new();
    for (tick, sample) in tracks.samples.iter().enumerate() {
        if sample.guessed & 1 == 0 {
            continue;
        }
        match out.last_mut().filter(|g| g.to == tick) {
            Some(guess) => guess.to += 1,
            None => out.push(Guess { from: tick, to: tick + 1, why: Why::Unsure }),
        }
    }
    for guess in &mut out {
        let time = |tick: usize| start + tick as f64 / HZ;
        let (from, to) = (time(guess.from) - 0.5 / HZ, time(guess.to) + 0.5 / HZ);
        let over: Vec<_> = seen.iter().filter(|o| o.time >= from && o.time < to).collect();
        let half = |n: usize| 2 * n >= over.len();
        let gone = over.iter().filter(|o| o.face.is_none()).count();
        let away = over.iter().filter(|o| o.face.as_ref().is_some_and(turned)).count();
        guess.why = match (gone, away) {
            _ if over.is_empty() => Why::Gone,
            (gone, _) if gone > 0 && half(gone) => Why::Gone,
            (_, away) if away > 0 && half(away) => Why::Turned,
            _ => Why::Unsure,
        };
    }
    out
}

/// The guess after `tick`, or the first one when there is none.
pub fn next_guess(guesses: &[Guess], tick: usize) -> Option<&Guess> {
    guesses.iter().find(|g| g.from > tick).or(guesses.first())
}

/// What the list says of a take.
pub fn take_words(tracks: &Tracks, guesses: &[Guess]) -> String {
    let all = tracks.samples.len().max(1);
    let missed: usize = guesses.iter().map(|g| g.to - g.from).sum();
    match guesses.len() {
        _ if 2 * missed > all => "Your lips are not seen for most of it".to_owned(),
        0 => "Seen all through".to_owned(),
        1 => "1 guess".to_owned(),
        n => format!("{n} guesses"),
    }
}

/// How many times both eyes shut.
pub fn blinks(tracks: &Tracks) -> usize {
    let shut = |s: &Sample| s.track.get(Channel::LeftBlink).min(s.track.get(Channel::RightBlink)) >= 0.6;
    let mut was = false;
    tracks.samples.iter().filter(|s| { let now = shut(s); !std::mem::replace(&mut was, now) && now }).count()
}

#[cfg(test)]
mod tests {
    use mocap::face::Calibration;

    use super::*;
    use crate::{Heard, made_up};

    fn read() -> (Heard, Vec<Guess>) {
        let (take, start, end) = made_up::take(3.0);
        let calibration = Calibration::from_observations(&take.observations, 0.0).unwrap();
        let heard = Heard::read(&take, &calibration, start, end).unwrap();
        let guesses = guesses(&heard.tracks, &take.observations, start);
        (heard, guesses)
    }

    #[test]
    fn turning_away_is_a_guess_and_says_so() {
        let (heard, guesses) = read();
        assert_eq!(guesses.len(), 1, "{guesses:?}");
        assert_eq!(guesses[0].why, Why::Turned);
        let at = made_up::AWAY.map(|t| (t * HZ) as usize);
        assert!(guesses[0].from.abs_diff(at[0]) <= 2 && guesses[0].to.abs_diff(at[1]) <= 2, "{guesses:?}");
        assert_eq!(take_words(&heard.tracks, &guesses), "1 guess");
        assert_eq!(next_guess(&guesses, 0), Some(&guesses[0]));
        // After the last one it begins again.
        assert_eq!(next_guess(&guesses, 89), Some(&guesses[0]));
    }

    #[test]
    fn a_face_that_is_gone_is_not_called_turned() {
        let (mut take, start, end) = made_up::take(3.0);
        for o in take.observations.iter_mut().filter(|o| (start + 2.0..start + 2.5).contains(&o.time)) {
            o.face = None;
        }
        let calibration = Calibration::from_observations(&take.observations, 0.0).unwrap();
        let heard = Heard::read(&take, &calibration, start, end).unwrap();
        let whys: Vec<_> = guesses(&heard.tracks, &take.observations, start).iter().map(|g| g.why).collect();
        assert_eq!(whys, [Why::Turned, Why::Gone]);
    }

    #[test]
    fn a_face_that_looks_away_is_not_seen() {
        assert_eq!(sight(&made_up::face(0.0, made_up::Look::default())), [Seen::Clear; 3]);
        assert_eq!(sight(&made_up::face(0.0, made_up::Look { yaw: 1.1, ..Default::default() })), [Seen::No; 3]);
    }

    #[test]
    fn a_blink_is_counted_once() {
        assert_eq!(blinks(&read().0.tracks), 1);
    }

    #[test]
    fn the_light_is_that_of_the_face_and_not_the_room() {
        let mut rgba = vec![250_u8; 64 * 64 * 4];
        for y in 16..48 {
            for x in 16..48 {
                rgba[(y * 64 + x) * 4..][..3].fill(20);
            }
        }
        assert_eq!(light(&rgba, [64, 64], [0.25, 0.25, 0.5, 0.5]), Some(Light::Dark));
        assert_eq!(light(&rgba, [64, 64], [0.0, 0.0, 0.2, 0.2]), Some(Light::Bright));
        assert_eq!(light(&rgba, [0, 0], [0.0; 4]), None);
    }
}
