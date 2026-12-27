//! The lipsync editor (docs/apps/studio/rich-editors.md, "Lipsync"): a
//! permutation's mouth curve as keys, the shapes they draw, and a curve
//! drawn from audio. The Lips screen has them with the line's words
//! (`app::lips`).
//!
//! The curve is the one [`App::sound_mouth`] shows (one jaw-aperture byte
//! per 30 Hz tick, `tags::sound::MOUTH_HZ`); keys are a sparse view of it
//! (`sound_edit::lipsync::keys_from_curve`) and a key edit redraws the
//! whole curve at its stored length through [`App::sound_mouth_write`], so
//! a lipsync edit is a mouth redraw: one undo step, saved with the map,
//! refused where that write is refused.
//!
//! **From the sound** (`sound_edit::lipsync::auto`, ours, not retail's method)
//! classifies each tick as silence, vowel, fricative or closure from its
//! loudness, zero-crossing rate and high-band share, and falls back to
//! loudness alone below 8 kHz or when asked. Its audio is the permutation's
//! own, a WAV or FLAC file, or a line the Voices batch said for this sound
//! (`voice.batch`), so a cloned line comes with a mouth curve.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use map::TagId;
use sound_edit::Wave;
use sound_edit::lipsync::{self, Auto, AutoOptions, Key, Shape};

use super::App;
use super::audition::{Clip, SoundError};
use super::sound_mouth::MouthWrite;

/// The keys a curve reads as by default: within 2% of full scale.
pub const TOLERANCE: f32 = 0.02;

/// A permutation's mouth curve as the editor shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Lipsync {
    pub curve: Arc<[u8]>,
    pub keys: Vec<Key>,
    /// The shape each tick draws as.
    pub shapes: Vec<Shape>,
    /// Redrawn and not saved.
    pub edited: bool,
}

/// Where **Auto** takes its audio from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutoSource {
    /// The permutation's own audio.
    Sound,
    /// A WAV or FLAC file.
    File(PathBuf),
    /// A row of the Voices batch, said.
    Line(u64),
}

/// The decoded clip as a wave.
pub fn wave_of(clip: &Clip) -> Wave {
    Wave {
        channels: clip.channels,
        rate: clip.rate,
        pcm: clip.pcm.to_vec(),
    }
}

/// Each tick's shape.
pub fn shapes(curve: &[u8]) -> Vec<Shape> {
    curve.iter().map(|&b| lipsync::shape_of(f32::from(b) / 255.0)).collect()
}

/// A WAV or FLAC file as a wave.
pub(crate) fn read_wave(path: &Path) -> Result<Wave, SoundError> {
    let bytes = std::fs::read(path).map_err(|e| SoundError::Failed(format!("{}: {e}", path.display())))?;
    Wave::from_audio(&bytes).map_err(|e| SoundError::Refused(format!("{}: {e}", path.display())))
}

impl App {
    /// The curve of permutation `permutation` of range `range` of sound
    /// `id` as keys within `tolerance` ([`TOLERANCE`] with none). Refused
    /// for an unvoiced permutation.
    pub fn lipsync_read(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        tolerance: Option<f32>,
    ) -> Result<Lipsync, SoundError> {
        let tolerance = tolerance.unwrap_or(TOLERANCE);
        if !(0.0..=1.0).contains(&tolerance) {
            return Err(SoundError::Refused("tolerance: 0 to 1".into()));
        }
        let curve = self
            .sound_mouth(id, range, permutation)?
            .ok_or_else(|| SoundError::Refused("this permutation is unvoiced: it has no mouth curve".into()))?;
        Ok(Lipsync {
            keys: lipsync::keys_from_curve(&curve, tolerance),
            shapes: shapes(&curve),
            edited: self.sound_mouth_is_edited(id, range, permutation),
            curve,
        })
    }

    /// Redraw the curve from `keys` (straight lines between them, the
    /// stored length): one mouth redraw.
    pub fn lipsync_set(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        keys: &[Key],
    ) -> Result<MouthWrite, SoundError> {
        let ticks = self
            .sound_mouth(id, range, permutation)?
            .ok_or_else(|| SoundError::Refused("this permutation is unvoiced: it has no mouth curve".into()))?
            .len();
        let curve = lipsync::curve_from_keys(keys, ticks).map_err(SoundError::Refused)?;
        self.sound_mouth_write(id, range, permutation, &curve)
    }

    /// Draw the curve from `source`'s audio at the stored length: one mouth
    /// redraw, and what **Auto** made of each tick.
    pub fn lipsync_auto(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        source: &AutoSource,
        options: &AutoOptions,
    ) -> Result<(MouthWrite, Auto), SoundError> {
        let ticks = self
            .sound_mouth(id, range, permutation)?
            .ok_or_else(|| SoundError::Refused("this permutation is unvoiced: it has no mouth curve to draw".into()))?
            .len();
        let wave = self.lipsync_wave(id, range, permutation, source)?;
        let auto = lipsync::auto(&wave, ticks, options).map_err(SoundError::Refused)?;
        let wrote = self.sound_mouth_write(id, range, permutation, &auto.curve)?;
        Ok((wrote, auto))
    }

    /// The audio `source` names.
    pub(super) fn lipsync_wave(&mut self, id: TagId, range: usize, permutation: usize, source: &AutoSource) -> Result<Wave, SoundError> {
        match source {
            AutoSource::Sound => Ok(wave_of(&*self.sound_clip(id, range, permutation)?)),
            AutoSource::File(path) => read_wave(path),
            AutoSource::Line(row) => {
                let file = self
                    .voices
                    .batch
                    .rows
                    .iter()
                    .find(|r| r.id == *row)
                    .ok_or_else(|| SoundError::Refused(format!("the Voices batch has no line {row}")))?
                    .said
                    .as_ref()
                    .map(|s| s.file.clone())
                    .ok_or_else(|| SoundError::Refused(format!("line {row} is not said yet: say it first")))?;
                read_wave(&file)
            }
        }
    }
}

#[cfg(test)]
#[path = "lipsync_tests.rs"]
mod tests;
