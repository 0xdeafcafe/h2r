//! How the tracks of an open sound are drawn: which volume lines are over
//! them, and which show a spectrogram in place of a waveform. None of it is
//! of the sound, so none of it is a step of Undo.
use std::collections::BTreeSet;
use std::sync::Arc;

use sound_edit::Audio;
use sound_edit::spectrogram::{Scale, Spectrogram, View, level_db};

use crate::app::map_pack::Picture;

/// Whose volume lines are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lines {
    #[default]
    None,
    Clips,
    Tracks,
}

impl Lines {
    pub const ALL: [Lines; 3] = [Lines::None, Lines::Clips, Lines::Tracks];

    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|l| *l == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }
}

/// The sound's authoring page. Visiting Record does not arm a microphone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundPage {
    #[default]
    Edit,
    Record,
    Game,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaySpeed {
    Half,
    ThreeQuarters,
    #[default]
    Normal,
    OneAndAHalf,
    Double,
}

impl PlaySpeed {
    pub const ALL: [Self; 5] = [Self::Half, Self::ThreeQuarters, Self::Normal, Self::OneAndAHalf, Self::Double];

    pub const fn factor(self) -> f64 {
        match self {
            Self::Half => 0.5,
            Self::ThreeQuarters => 0.75,
            Self::Normal => 1.0,
            Self::OneAndAHalf => 1.5,
            Self::Double => 2.0,
        }
    }
}

/// How a sound is looked at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub page: SoundPage,
    pub pencil: bool,
    pub free: bool,
    pub speed: PlaySpeed,
    /// A percentage requested by the API, applied on the next Edit frame.
    pub zoom_request: Option<f32>,
    pub lines: Lines,
    /// The tracks that show a spectrogram.
    pub spectrograms: BTreeSet<u64>,
    /// Tracks that show the waveform above their spectrogram.
    pub spectrogram_with_wave: BTreeSet<u64>,
    /// How frequencies are spread up one.
    pub scale: Scale,
}

impl Look {
    /// The lowest and the highest frequency of a spectrogram, Hz, of sound
    /// at `rate`.
    pub fn ends(&self, rate: u32) -> [f64; 2] {
        // An octave has no end downwards.
        let low = if self.scale == Scale::Log { 40.0 } else { 0.0 };
        [low, f64::from(rate) / 2.0]
    }
}

/// Samples to a spectrum: about a twentieth of a second.
fn size_of(rate: u32) -> usize {
    if rate >= 32_000 { 2048 } else { 1024 }
}

/// The level drawn darkest, dB. A sine as loud as a file can hold is 0.
const DARK_DB: f64 = -100.0;
/// The colours from there up, as how far up and what.
const RAMP: [(f64, [f64; 3]); 5] = [
    (0.0, [20.0, 20.0, 28.0]),
    (0.3, [62.0, 35.0, 110.0]),
    (0.55, [170.0, 50.0, 110.0]),
    (0.78, [245.0, 125.0, 50.0]),
    (1.0, [255.0, 240.0, 170.0]),
];

/// The colour of each level of a spectrogram ([`level_db`]).
fn colours() -> Vec<[u8; 4]> {
    let of = |level: u8| {
        let up = (1.0 - level_db(level) / DARK_DB).clamp(0.0, 1.0);
        let n = RAMP.iter().rposition(|r| r.0 <= up).unwrap_or(0).min(RAMP.len() - 2);
        let ((from, a), (to, b)) = (RAMP[n], RAMP[n + 1]);
        let along = (up - from) / (to - from);
        let [r, g, b] = [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * along).round() as u8);
        [r, g, b, 255]
    };
    (0..=u8::MAX).map(of).collect()
}

/// The spectrogram of one clip.
struct Kept {
    clip: u64,
    of: Spectrogram,
    view: View,
    /// How loud the clip is over each column.
    gains: Vec<f32>,
    picture: Arc<Picture>,
    /// Columns that are not worked out.
    missing: usize,
    /// It has got further since its picture was drawn.
    further: bool,
    wanted: bool,
}

/// The spectrograms on show, worked out in turn from one budget.
#[derive(Default)]
pub(super) struct Spectra {
    kept: Vec<Kept>,
    colours: Vec<[u8; 4]>,
}

impl Spectra {
    /// What `view` shows of `audio`, which `clip` plays `gains` times as loud
    /// column by column, as far as it is worked out, and whether that is all.
    /// Asking is what has it worked out, and kept past the next
    /// [`Self::tidy`].
    pub(super) fn picture(&mut self, clip: u64, audio: &Audio, view: View, gains: Vec<f32>) -> Result<(Arc<Picture>, bool), String> {
        if self.colours.is_empty() {
            self.colours = colours();
        }
        let at = self.kept.iter().position(|k| k.clip == clip && k.of.audio().same(audio));
        let kept = match at {
            Some(at) => &mut self.kept[at],
            None => {
                self.kept.retain(|k| k.clip != clip);
                let mut of = Spectrogram::new(audio, size_of(audio.rate()))?;
                of.want(&view);
                let picture = Arc::new(Picture { width: 0, height: 0, rgba: Vec::new() });
                self.kept.push(Kept { clip, of, view, gains: Vec::new(), picture, missing: 0, further: true, wanted: true });
                self.kept.last_mut().expect("just added")
            }
        };
        kept.wanted = true;
        if kept.view != view {
            kept.of.want(&view);
            kept.view = view;
            kept.further = true;
        }
        if kept.further || kept.gains != gains {
            kept.gains = gains;
            kept.further = false;
            kept.draw(&self.colours);
        }
        Ok((kept.picture.clone(), kept.missing == 0))
    }

    /// Work on those that are not done for as long as `more` says to; at
    /// least one column. Whether all are done.
    pub(super) fn work(&mut self, more: &mut dyn FnMut() -> bool) -> bool {
        let mut going = true;
        for k in self.kept.iter_mut().filter(|k| k.missing > 0) {
            if !going {
                return false;
            }
            k.further = true;
            let done = k.of.work(|| {
                going = more();
                going
            });
            if !done {
                return false;
            }
        }
        true
    }

    /// Let go of those that were not asked for since the last time.
    pub(super) fn tidy(&mut self) {
        self.kept.retain(|k| k.wanted);
        self.kept.iter_mut().for_each(|k| k.wanted = false);
    }
}

/// The spectrograms of a take that is on no tracks, a side of it each.
#[derive(Default)]
pub struct Pitches(Spectra);

impl Pitches {
    /// How long a frame may spend on them.
    const SPEND: std::time::Duration = std::time::Duration::from_millis(6);

    /// Frames `from` to `to` of side `side`, whose sound is `audio`, and
    /// whether all of it is worked out.
    pub fn picture(&mut self, side: u64, audio: &Audio, [from, to]: [f64; 2], [width, height]: [usize; 2]) -> Result<(Arc<Picture>, bool), String> {
        let look = Look::default();
        let [low_hz, high_hz] = look.ends(audio.rate());
        let view = View { from, to, width, height, low_hz, high_hz, scale: look.scale };
        self.0.picture(side, audio, view, vec![1.0; width])
    }

    /// Work on what is not done yet. Whether it all is.
    pub fn work(&mut self) -> bool {
        let began = timeline::host_clock::Instant::now();
        self.0.work(&mut || began.elapsed() < Self::SPEND)
    }
}

impl Kept {
    fn draw(&mut self, colours: &[[u8; 4]]) {
        let levels = self.of.picture(&self.view);
        self.missing = levels.missing;
        // A step of a level is half a dB.
        let louder: Vec<i32> = self.gains.iter().map(|g| (40.0 * g.max(1e-6).log10()).round() as i32).collect();
        let mut rgba = Vec::with_capacity(levels.levels.len() * 4);
        for row in levels.levels.chunks(levels.width.max(1)) {
            for (level, louder) in row.iter().zip(&louder) {
                let level = (i32::from(*level) + louder).clamp(0, 255) as usize;
                rgba.extend(colours[level]);
            }
        }
        self.picture = Arc::new(Picture { width: levels.width as u32, height: levels.height as u32, rgba });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_bright_at_its_own_height_and_as_loud_as_it_is_heard() {
        let rate = 22_050;
        let tone = (0..rate).map(|n| (std::f32::consts::TAU * 2000.0 * n as f32 / rate as f32).sin()).collect();
        let audio = Audio::new(1, rate, tone).unwrap();
        let look = Look { scale: Scale::Linear, ..Look::default() };
        let [low_hz, high_hz] = look.ends(rate);
        let view = View { from: 0.0, to: f64::from(rate), width: 40, height: 100, low_hz, high_hz, scale: look.scale };
        let mut spectra = Spectra::default();
        // The first half silent, the second as it is.
        let gains: Vec<f32> = (0..40).map(|n| if n < 20 { 0.0 } else { 1.0 }).collect();
        let (_, whole) = spectra.picture(7, &audio, view, gains.clone()).unwrap();
        assert!(!whole, "nothing is worked out yet");
        assert!(!spectra.work(&mut || false), "one column at a time");
        assert!(spectra.work(&mut || true));
        let (picture, whole) = spectra.picture(7, &audio, view, gains.clone()).unwrap();
        assert!(whole);
        assert_eq!((picture.width, picture.height, picture.rgba.len()), (40, 100, 16_000));
        let red = |x: usize, y: usize| picture.rgba[(y * 40 + x) * 4];
        // 2000 of 11,025 Hz is 18 rows up of 100.
        let bright = (0..100).max_by_key(|y| red(30, *y)).unwrap();
        assert!((80..=83).contains(&bright), "row {bright}");
        assert_eq!((red(30, bright), red(30, 20), red(5, bright)), (255, 20, 20));
        // The same again is the same picture, and one not asked for goes.
        let again = spectra.picture(7, &audio, view, gains).unwrap().0;
        assert!(Arc::ptr_eq(&picture, &again));
        spectra.tidy();
        spectra.tidy();
        assert!(spectra.kept.is_empty());
    }

    #[test]
    fn the_colours_go_from_dark_to_light() {
        let all = colours();
        let bright = |c: [u8; 4]| c.iter().take(3).map(|v| u32::from(*v)).sum::<u32>();
        assert_eq!(all.len(), 256);
        assert!(all.windows(2).all(|w| bright(w[0]) <= bright(w[1])));
        assert_eq!((all[0], all[240]), ([20, 20, 28, 255], [255, 240, 170, 255]));
    }
}
