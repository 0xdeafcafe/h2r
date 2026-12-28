//! What the native window reads and plays of a sound besides a take of the
//! open level: a package's drafts, every take's levels as its worker measured
//! them, and the codec tables of the source's executable.
use std::sync::Arc;

use map::TagId;

use super::super::assets::CopyRefusal;
use super::super::{App, sound_edit};
use super::{Clip, NEEDS_EXECUTABLE, SoundError, SoundInfo, SoundRow, Started, load_tables};

/// A sound read from the source map that holds it, not from a shown map
/// ([`App::sound_held`]): what the Wave tab draws with no map open.
#[derive(Clone)]
pub struct HeldSound {
    /// The map it was read from.
    pub map: String,
    pub info: SoundInfo,
    /// Every permutation, pitch range by pitch range.
    pub takes: Vec<HeldTake>,
}

/// One permutation of a [`HeldSound`]: its audio, or why it does not decode.
#[derive(Clone)]
pub struct HeldTake {
    pub range: usize,
    pub permutation: usize,
    pub clip: Result<Arc<Clip>, String>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(in crate::app) fn sound_key(&self, id: TagId) -> (String, TagId) {
        let source = self
            .source
            .as_ref()
            .map(|s| s.path().display().to_string())
            .unwrap_or_default();
        (
            format!("{source}|{}", self.shown_map_name().unwrap_or_default()),
            id,
        )
    }

    /// The codec tables, from the source's executable (read once per
    /// source).
    pub(super) fn sound_tables(&mut self) -> Result<Arc<wma::Tables>, SoundError> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| SoundError::Refused(NEEDS_EXECUTABLE.into()))?;
        let key = source.path().display().to_string();
        if let Some((k, t)) = &self.audition.tables
            && *k == key
        {
            return Ok(t.clone());
        }
        let bytes = source
            .executable()
            .map(|(_, bytes)| bytes)
            .map_err(|_| SoundError::Refused(NEEDS_EXECUTABLE.into()))?;
        let tables = Arc::new(load_tables(&bytes)?);
        self.audition.tables = Some((key, tables.clone()));
        Ok(tables)
    }

    /// Every permutation of sound `id` as the sound document lists it: the
    /// levels of each ([`audio::meter::measure`] on the clip `sound_clip`
    /// decodes, the numbers `sound.measure` reports) and its mouth
    /// curve's length. A permutation that does not decode keeps its row
    /// with the reason.
    pub fn sound_rows(&mut self, id: TagId) -> Result<Vec<SoundRow>, SoundError> {
        if let Some(rows) = self.read_rows(id) {
            return Ok(rows);
        }
        self.measured_rows(id)
    }

    /// The output's rate, Hz, opening it if it is not open: what
    /// [`Self::sound_play_stereo`] takes its samples at.
    pub fn sound_output_rate(&mut self) -> Result<u32, SoundError> {
        Ok(self.audition.output()?.rate())
    }

    /// Play interleaved stereo `samples` made at [`Self::sound_output_rate`]
    /// (the music editor's mix) from frame `from`, repeating `region`
    /// when given; the output's name.
    pub fn sound_play_stereo(
        &mut self,
        samples: Arc<[f32]>,
        from: usize,
        region: Option<(usize, usize)>,
    ) -> Result<&'static str, SoundError> {
        let out = self.audition.output()?;
        out.play_looped(samples, from, region);
        let name = out.name();
        self.audition.draft = None;
        self.audition.now = None;
        Ok(name)
    }

    /// Render the current package edit list without caching its samples.
    pub(crate) fn sound_draft_clip(&self, package: &str, source: &str, permutation: Option<usize>) -> Result<Clip, SoundError> {
        let error = |e| match e {
            CopyRefusal::Params(m) | CopyRefusal::Refused(m) => SoundError::Refused(m),
            CopyRefusal::Failed(m) => SoundError::Failed(m),
        };
        let sound = sound_edit::open(&self.data_root(), package, source).map_err(error)?;
        let wave = sound.rendered(permutation, None).map_err(error)?;
        Ok(Clip { rate: wave.rate, channels: wave.channels, pcm: wave.pcm.into() })
    }

    /// Render the current package edit list on every request, then audition it.
    pub fn sound_play_draft(&mut self, package: &str, source: &str, permutation: Option<usize>, looping: bool) -> Result<Started, SoundError> {
        let clip = self.sound_draft_clip(package, source, permutation)?;
        let out = self.audition.output()?;
        let rate = out.rate();
        let samples: Arc<[f32]> = clip.stereo(rate).into();
        let region = looping.then_some((0, samples.len() / 2));
        out.play_looped(samples, 0, region);
        let output = out.name();
        self.audition.now = None;
        self.audition.draft = Some((package.into(), source.into(), permutation, looping));
        Ok(Started { frames: clip.frames(), rate: clip.rate, channels: clip.channels, duration_ms: clip.duration_ms(), from_ms: 0, output })
    }

    /// Refresh an explicitly started draft loop after an edit; stop a
    /// one-shot or a loop that can no longer be rendered.
    pub fn sound_draft_changed(&mut self, package: &str, source: &str) {
        let Some((p, s, permutation, looping)) = self.audition.draft.clone() else { return; };
        if p != package || s != source || !self.audition.is_playing() { return; }
        if !looping || self.sound_play_draft(&p, &s, permutation, true).is_err() {
            self.sound_stop();
        }
    }

}
