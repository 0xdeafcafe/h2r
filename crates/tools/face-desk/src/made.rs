//! What a person chose of a take, and the performance it makes.

use mocap::face::{Channel, SourceTrack, Stretch, Track, Tracks, blend};
use serde::{Deserialize, Serialize};
use sound_edit::words::Word;

use crate::HZ;
use crate::take::{Heard, shut, word_tracks};

/// Everything that is chosen of one take. A new one plays the face as it was
/// seen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// What the mouth comes from, in order and apart. Everywhere else it is
    /// the face.
    pub stretches: Vec<Stretch>,
    /// Guesses a person looked at and left as they are, by their first tick.
    pub right: Vec<usize>,
    /// 0 to 1.
    pub smooth: f32,
    /// How far the mouth opens, times what was seen. 0 to 2.
    pub mouth: f32,
    pub brows: f32,
    /// The words' M, B and P shut the lips.
    pub shut: bool,
    /// Blinks as they were. Off, the eyes stay open.
    pub blinks: bool,
    /// How long before the sound the lips move, in milliseconds.
    pub lead: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { stretches: Vec::new(), right: Vec::new(), smooth: 0.0, mouth: 1.0, brows: 1.0, shut: true, blinks: true, lead: 0.0 }
    }
}

impl Settings {
    /// The furthest the lips lead or follow, in milliseconds.
    pub const LEAD: f32 = 200.0;
    /// The most a mouth or a brow is made of.
    pub const MOST: f32 = 2.0;

    /// Have `stretch` say what its ticks come from. What it covers of the
    /// others is cut out of them.
    pub fn lay(&mut self, stretch: Stretch) {
        self.clear(stretch.from, stretch.to);
        if stretch.source != SourceTrack::Face && stretch.from < stretch.to {
            self.stretches.push(stretch);
        }
        self.stretches.sort_by_key(|s| s.from);
    }

    /// Give the ticks back to the face.
    fn clear(&mut self, from: usize, to: usize) {
        let mut kept = Vec::with_capacity(self.stretches.len() + 1);
        for s in self.stretches.drain(..) {
            kept.extend([Stretch { to: s.to.min(from), ..s }, Stretch { from: s.from.max(to), ..s }].into_iter().filter(|s| s.from < s.to));
        }
        self.stretches = kept;
    }

    /// Cut the stretch over `tick` in two. Whether there was one to cut.
    pub fn slice(&mut self, tick: usize) -> bool {
        let Some(n) = self.stretches.iter().position(|s| s.from < tick && tick < s.to) else { return false };
        let second = Stretch { from: tick, ..self.stretches[n] };
        self.stretches[n].to = tick;
        self.stretches.insert(n + 1, second);
        true
    }

    /// What is out of range, in words.
    pub fn check(&self, ticks: usize) -> Result<(), String> {
        let within = |name: &str, value: f32, [low, high]: [f32; 2]| {
            if (low..=high).contains(&value) { Ok(()) } else { Err(format!("{name} is between {low} and {high}")) }
        };
        within("Smooth", self.smooth, [0.0, 1.0])?;
        within("Mouth", self.mouth, [0.0, Self::MOST])?;
        within("Brows", self.brows, [0.0, Self::MOST])?;
        within("Lips lead by", self.lead, [-Self::LEAD, Self::LEAD])?;
        let mut end = 0;
        for s in &self.stretches {
            if s.from < end || s.from >= s.to || s.to > ticks {
                return Err(format!("The stretch from tick {} to {} is over another, or outside the take's {ticks} ticks", s.from, s.to));
            }
            end = s.to;
            let part = s.weights.unwrap_or_default();
            if s.source == SourceTrack::Blend && (part.face + part.words + part.sound <= 0.0 || [part.face, part.words, part.sound].iter().any(|w| !(0.0..=1.0).contains(w))) {
                return Err("A blend needs more than 0% of something".to_owned());
            }
        }
        Ok(())
    }
}

/// The whole take as stretches one after another, the face's between the
/// others.
pub fn sources(settings: &Settings, ticks: usize) -> Vec<Stretch> {
    let face = |from: usize, to: usize| Stretch { from, to, source: SourceTrack::Face, weights: None };
    let mut out = Vec::new();
    let mut at = 0;
    for s in &settings.stretches {
        let s = Stretch { to: s.to.min(ticks), ..*s };
        if s.from > at {
            out.push(face(at, s.from.min(ticks)));
        }
        if s.from < s.to {
            out.push(s);
            at = s.to;
        }
    }
    if at < ticks {
        out.push(face(at, ticks));
    }
    out
}

/// The stretch `tick` is in.
pub fn stretch_at(settings: &Settings, ticks: usize, tick: usize) -> Option<Stretch> {
    sources(settings, ticks).into_iter().find(|s| (s.from..s.to).contains(&tick))
}

/// The performance: every stretch from what it comes from, then what is
/// chosen of the whole take.
pub fn made(heard: &Heard, words: &[Word], settings: &Settings) -> Result<Tracks, String> {
    let ticks = heard.ticks();
    settings.check(ticks)?;
    let uses = |source| settings.stretches.iter().any(|s| s.uses(source));
    if uses(SourceTrack::Words) && words.is_empty() {
        return Err("Type what is said first: a stretch comes from the words".to_owned());
    }
    if uses(SourceTrack::Sound) && heard.sound.is_none() {
        return Err("The take has no voice, and a stretch comes from the sound".to_owned());
    }
    let said = (!words.is_empty()).then(|| word_tracks(words, ticks));
    let mut out = blend(&heard.tracks, said.as_deref(), heard.sound.as_deref(), &settings.stretches)?;

    smooth(&mut out, settings.smooth);
    lead(&mut out, settings.lead);
    for (tick, sample) in out.samples.iter_mut().enumerate() {
        let track = &mut sample.track;
        for channel in Channel::MOUTH.into_iter().filter(|c| *c != Channel::Closed) {
            scale(track, channel, settings.mouth);
        }
        for channel in [Channel::LeftBrowUp, Channel::LeftBrowDown, Channel::RightBrowUp, Channel::RightBrowDown] {
            scale(track, channel, settings.brows);
        }
        if !settings.blinks {
            track.set(Channel::LeftBlink, 0.0);
            track.set(Channel::RightBlink, 0.0);
        }
        // An M is heard when the lips part, so it leads with the rest.
        let said_at = tick as f64 + f64::from(settings.lead) / 1000.0 * HZ;
        if track.get(Channel::Closed) >= 1.0 || settings.shut && shut(words, said_at) {
            for channel in Channel::MOUTH {
                track.set(channel, if channel == Channel::Closed { 1.0 } else { 0.0 });
            }
        }
    }
    Ok(out)
}

fn scale(track: &mut Track, channel: Channel, by: f32) {
    track.set(channel, (track.get(channel) * by).clamp(0.0, 1.0));
}

/// Takes the corners off, the same forwards and backwards so that nothing
/// comes late. Shut lips and blinks are left as sharp as they are.
fn smooth(tracks: &mut Tracks, by: f32) {
    let keep = by.clamp(0.0, 1.0) * 0.85;
    if keep <= 0.0 || tracks.samples.is_empty() {
        return;
    }
    let sharp = [Channel::Closed, Channel::LeftBlink, Channel::RightBlink];
    for channel in Channel::ALL.into_iter().filter(|c| !sharp.contains(c)) {
        let mut values: Vec<f32> = tracks.samples.iter().map(|s| s.track.get(channel)).collect();
        let mut last = values[0];
        for v in &mut values {
            last += (*v - last) * (1.0 - keep);
            *v = last;
        }
        for v in values.iter_mut().rev() {
            last += (*v - last) * (1.0 - keep);
            *v = last;
        }
        for (sample, v) in tracks.samples.iter_mut().zip(values) {
            sample.track.set(channel, v);
        }
    }
}

/// The mouth earlier by `ms`, and what is after its end held.
fn lead(tracks: &mut Tracks, ms: f32) {
    if ms == 0.0 || tracks.samples.is_empty() {
        return;
    }
    let was: Vec<Track> = tracks.samples.iter().map(|s| s.track.clone()).collect();
    let by = ms / 1000.0 * HZ as f32;
    for (tick, sample) in tracks.samples.iter_mut().enumerate() {
        let at = (tick as f32 + by).clamp(0.0, (was.len() - 1) as f32);
        let (a, part) = (at as usize, at.fract());
        let b = (a + 1).min(was.len() - 1);
        for channel in Channel::MOUTH {
            let (x, y) = (was[a].get(channel), was[b].get(channel));
            sample.track.set(channel, x + (y - x) * part);
        }
    }
}

#[cfg(test)]
mod tests {
    use mocap::face::{BlendWeights, Calibration};
    use sound_edit::words;

    use super::*;
    use crate::made_up;

    fn heard() -> Heard {
        let (take, start, end) = made_up::take(3.0);
        let calibration = Calibration::from_observations(&take.observations, 0.0).unwrap();
        Heard::read(&take, &calibration, start, end).unwrap()
    }

    fn from(source: SourceTrack, from: usize, to: usize) -> Stretch {
        Stretch { from, to, source, weights: None }
    }

    #[test]
    fn a_new_take_plays_the_face_as_it_was_seen() {
        let heard = heard();
        let plain = Settings { shut: false, ..Settings::default() };
        assert_eq!(made(&heard, &[], &plain).unwrap(), heard.tracks);
    }

    #[test]
    fn a_stretch_laid_over_others_cuts_them() {
        let mut s = Settings::default();
        s.lay(from(SourceTrack::Words, 10, 40));
        s.lay(from(SourceTrack::Sound, 20, 25));
        let spans = |s: &Settings| s.stretches.iter().map(|s| (s.from, s.to, s.source)).collect::<Vec<_>>();
        assert_eq!(spans(&s), [(10, 20, SourceTrack::Words), (20, 25, SourceTrack::Sound), (25, 40, SourceTrack::Words)]);
        // The face over it takes it away.
        s.lay(from(SourceTrack::Face, 15, 30));
        assert_eq!(spans(&s), [(10, 15, SourceTrack::Words), (30, 40, SourceTrack::Words)]);
        assert_eq!(sources(&s, 45).iter().map(|s| (s.from, s.to)).collect::<Vec<_>>(), [(0, 10), (10, 15), (15, 30), (30, 40), (40, 45)]);
        assert_eq!(stretch_at(&s, 45, 32).map(|s| s.source), Some(SourceTrack::Words));
        assert!(s.slice(35) && !s.slice(35) && !s.slice(2));
        assert!(s.check(45).is_ok() && s.check(38).is_err());
    }

    #[test]
    fn words_change_the_mouth_and_leave_the_brows() {
        let heard = heard();
        let words = words::fit(heard.voice.as_ref().unwrap(), heard.ticks(), "one two three").unwrap();
        let mut s = Settings { shut: false, ..Settings::default() };
        s.lay(from(SourceTrack::Words, 30, 60));
        let made = made(&heard, &words, &s).unwrap();
        let differs = |c: Channel| made.samples.iter().zip(&heard.tracks.samples).any(|(a, b)| a.track.get(c) != b.track.get(c));
        assert!(differs(Channel::Open) && !differs(Channel::LeftBrowUp) && !differs(Channel::Yaw));
        assert_eq!(made.samples[..30], heard.tracks.samples[..30]);
        assert!(super::made(&heard, &[], &s).unwrap_err().contains("Type what is said"));
    }

    #[test]
    fn a_blend_of_nothing_is_refused_in_words() {
        let mut s = Settings::default();
        s.lay(Stretch { weights: Some(BlendWeights::default()), ..from(SourceTrack::Blend, 0, 5) });
        assert!(made(&heard(), &[], &s).unwrap_err().contains("more than 0%"));
    }

    #[test]
    fn how_far_the_mouth_opens_and_when() {
        let heard = heard();
        let open = |s: Settings| made(&heard, &[], &Settings { shut: false, ..s }).unwrap().mouth_curve();
        let (plain, shut, early) = (open(Settings::default()), open(Settings { mouth: 0.0, ..Settings::default() }), open(Settings { lead: 100.0, ..Settings::default() }));
        assert!(shut.iter().all(|v| *v == 0));
        assert_eq!(early[..80], plain[3..83]);
        let rough = |c: &[u8]| c.windows(2).map(|w| u32::from(w[0].abs_diff(w[1]))).sum::<u32>();
        assert!(rough(&open(Settings { smooth: 1.0, ..Settings::default() })) < rough(&plain) / 2);
    }

    #[test]
    fn eyes_stay_open_without_blinks() {
        let made = made(&heard(), &[], &Settings { blinks: false, ..Settings::default() }).unwrap();
        assert!(made.samples.iter().all(|s| s.track.get(Channel::LeftBlink) == 0.0));
    }
}
