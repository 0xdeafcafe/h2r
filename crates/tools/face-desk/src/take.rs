//! A recording turned into what the page works with.

use mocap::face::{self, Audio, AudioCue, Calibration, Channel, Clean, FaceTake, Track, Tracks};
use sound_edit::Wave;
use sound_edit::lipsync::Class;
use sound_edit::mouth;
use sound_edit::words::{self, Amounts, Shape, Word};

use crate::HZ;

/// A take once it is read: the face at every tick, the voice, and the mouth
/// the voice alone would make.
#[derive(Clone, Debug)]
pub struct Heard {
    pub tracks: Tracks,
    pub voice: Option<Wave>,
    pub sound: Option<Vec<Track>>,
}

impl Heard {
    /// Read `take` from `start` to `end`, seconds on its own clock.
    pub fn read(take: &FaceTake, calibration: &Calibration, start: f64, end: f64) -> Result<Self, String> {
        let voice = take.voice(start, end)?.map(|(rate, pcm)| Wave { rate, channels: 1, pcm });
        let ticks = ((end - start) * HZ - 1e-6).ceil().max(0.0) as usize;
        let (sound, cues) = match &voice {
            Some(voice) => {
                let (sound, cues) = sound_tracks(voice, ticks)?;
                (Some(sound), cues)
            }
            None => (None, Vec::new()),
        };
        let mut tracks = face::clean(take, calibration, Clean { start, end, audio: &cues })?;
        tracks.start = 0.0;
        Ok(Self { tracks, voice, sound })
    }

    pub fn ticks(&self) -> usize {
        self.tracks.samples.len()
    }

    /// Seconds.
    pub fn length(&self) -> f32 {
        (self.ticks() as f64 / HZ) as f32
    }
}

fn shape_track(amounts: &Amounts) -> Track {
    let mut track = Track::default();
    for (channel, value) in [
        (Channel::Open, amounts.jaw(&Amounts::JAW)),
        (Channel::Wide, amounts.get(Shape::Wide)),
        (Channel::Pucker, amounts.get(Shape::Round)),
        (Channel::Closed, amounts.get(Shape::Closed)),
        (Channel::Teeth, amounts.get(Shape::Teeth)),
    ] {
        track.set(channel, value as f32);
    }
    track
}

/// The mouth the fitted words make, a tick each. An M, B or P shuts the lips
/// all the way, whatever is said beside it.
pub fn word_tracks(words: &[Word], ticks: usize) -> Vec<Track> {
    let track = |tick: usize| {
        let at = tick as f64;
        let mut track = shape_track(&words::shapes_at(words, at));
        if shut(words, at) {
            track.set(Channel::Closed, 1.0);
        }
        track
    };
    (0..ticks).map(track).collect()
}

/// Whether the words shut the lips at `at`.
pub(crate) fn shut(words: &[Word], at: f64) -> bool {
    words.iter().flat_map(|w| &w.pieces).any(|p| p.shape == Shape::Closed && p.from <= at && at < p.to)
}

/// The mouth a voice makes, a tick each, and what it tells the clean-up.
pub fn sound_tracks(voice: &Wave, ticks: usize) -> Result<(Vec<Track>, Vec<AudioCue>), String> {
    let heard = mouth::hear(voice, ticks, &mouth::Options::default())?;
    let one = |tick: usize| {
        let mut track = shape_track(&heard.keys.weights_at(tick as f64));
        let closure = heard.classes.get(tick) == Some(&Class::Closure);
        if closure {
            track.set(Channel::Closed, 1.0);
        }
        let cue = AudioCue { closure, open: Some(track.get(Channel::Open)) };
        (track, cue)
    };
    Ok((0..ticks).map(one).unzip())
}

/// How loud a stretch of sound is, 0 to 1.
fn level(pcm: &[i16]) -> f32 {
    let sum: f32 = pcm.iter().map(|&v| (f32::from(v) / 32768.0).powi(2)).sum();
    (sum / pcm.len().max(1) as f32).sqrt()
}

/// How loud it is, in decibels under full. None for silence.
pub fn loud(pcm: &[i16]) -> Option<f32> {
    Some(level(pcm)).filter(|l| *l > 1e-5).map(|l| 20.0 * l.log10())
}

/// Hears when somebody stops talking.
#[derive(Clone, Debug, Default)]
pub struct Hush {
    room: f32,
    spoken: f64,
    last: Option<f64>,
}

impl Hush {
    /// Quiet for this long after talking is the end of the line.
    pub const QUIET: f64 = 0.8;
    /// Less than this is a knock on the desk.
    const SPOKEN: f64 = 0.14;

    /// Hear some more. What comes before `from` is the room and not the
    /// person. Whether they have stopped.
    pub fn hear(&mut self, audio: &Audio, from: f64) -> bool {
        let long = audio.pcm.len() as f64 / f64::from(audio.rate.max(1));
        let end = audio.time + long;
        if audio.pcm.is_empty() || !end.is_finite() {
            return false;
        }
        let level = level(&audio.pcm);
        if end <= from {
            self.room += (level - self.room) * 0.1;
            return false;
        }
        if level >= (3.0 * self.room).clamp(0.006, 0.08) {
            self.spoken += long;
            self.last = Some(end);
        }
        self.spoken >= Self::SPOKEN && self.last.is_some_and(|last| end - last >= Self::QUIET)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up;

    fn audio(time: f64, level: i16) -> Audio {
        Audio { time, rate: 1000, pcm: (0..100).map(|i| if i % 2 == 0 { level } else { -level }).collect() }
    }

    #[test]
    fn a_made_up_take_is_read_with_its_voice() {
        let (take, start, end) = made_up::take(1.5);
        let calibration = Calibration::from_observations(&take.observations, 0.0).unwrap();
        let heard = Heard::read(&take, &calibration, start, end).unwrap();
        assert_eq!(heard.ticks(), 45);
        assert!(heard.voice.is_some() && heard.sound.as_ref().is_some_and(|s| s.len() == 45));
        let curve = heard.tracks.mouth_curve();
        assert!(*curve.iter().max().unwrap() > 120 && *curve.iter().min().unwrap() < 30, "{curve:?}");
    }

    #[test]
    fn it_stops_after_the_line_and_not_before_it() {
        let mut hush = Hush::default();
        // The room, then a pause before the first word.
        assert!((0..20).all(|i| !hush.hear(&audio(f64::from(i) * 0.1, 20), 2.0)));
        assert!((20..40).all(|i| !hush.hear(&audio(f64::from(i) * 0.1, 20), 2.0)));
        assert!((40..50).all(|i| !hush.hear(&audio(f64::from(i) * 0.1, 8000), 2.0)));
        let stopped = (50..70).position(|i| hush.hear(&audio(f64::from(i) * 0.1, 20), 2.0));
        // 0.8 seconds of quiet, to the nearest part that is heard.
        assert!(matches!(stopped, Some(7 | 8)), "{stopped:?}");
    }

    #[test]
    fn a_knock_is_not_talking() {
        let mut hush = Hush::default();
        assert!(!hush.hear(&audio(1.0, 9000), 0.0));
        assert!((11..40).all(|i| !hush.hear(&audio(f64::from(i) * 0.1, 0), 0.0)));
    }

    #[test]
    fn loudness_is_under_full_scale() {
        assert_eq!(loud(&[]), None);
        assert_eq!(loud(&[0; 50]), None);
        let half = loud(&audio(0.0, 16384).pcm).unwrap();
        assert!((half + 6.02).abs() < 0.05, "{half}");
    }

    #[test]
    fn an_m_shuts_the_lips() {
        let voice = made_up::voice(8000, 1.0, |_| 1.0);
        let words = words::fit(&voice, 30, "mama").unwrap();
        let tracks = word_tracks(&words, 30);
        assert!(tracks.iter().any(|t| t.get(Channel::Closed) == 1.0));
        assert!(tracks.iter().any(|t| t.get(Channel::Open) > 0.5));
    }
}
