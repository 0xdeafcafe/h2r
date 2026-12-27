//! What the native window reads and plays of a sound besides a take of the
//! open level: a loop of a part, a package's drafts, the mouth curves, every
//! take's levels, and the codec tables of the source's executable.
use std::sync::Arc;

use map::TagId;
use tags::sound::Permutation;

use super::super::assets::CopyRefusal;
use super::super::{App, sound_edit};
use super::{Clip, NEEDS_EXECUTABLE, Raw, SoundError, SoundInfo, Started, load_tables};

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

/// One permutation's row in the sound document: its size, its levels
/// (the numbers `sound.measure` gives it) or why they are not there, and
/// the length of its mouth curve.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundRow {
    pub range: usize,
    pub permutation: usize,
    pub encoded_bytes: u32,
    /// Measured on the decoded audio, or the refusal's words.
    pub levels: Result<audio::meter::Levels, String>,
    /// Ticks of the mouth curve; `None` when the permutation has none or
    /// the curve did not read.
    pub mouth_ticks: Option<usize>,
}

/// One `snd!` of the shown map and its header's class byte (`+2`, not
/// named: docs/formats/tags/sound.md), for `sound.measure`'s reference set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundTag {
    pub id: TagId,
    pub name: String,
    pub class: u8,
    /// How long its longest permutation is.
    pub ms: u32,
}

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

    /// The mouth curve of permutation `permutation` of pitch range `range`
    /// of sound `id`: one jaw-aperture byte per 30 Hz tick
    /// ([`tags::sound::MOUTH_HZ`]), read from the sound's extra-info
    /// resource, or the one the package Studio saves to gives the
    /// permutation. `Ok(None)` when it has neither. Read once, then
    /// kept; it needs no executable, so it is read even when the audio is
    /// not decoded.
    pub fn sound_mouth(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Option<Arc<[u8]>>, SoundError> {
        let stored = self.sound_mouth_stored(id, range, permutation)?;
        // A redrawn curve shows in place of the stored one until it is
        // saved or reverted.
        let drawn = self.mouth_edited(id, range, permutation);
        if stored.is_some() {
            // The package's, unless the map has a file of its own to be
            // drawn in.
            if drawn.is_none() && (self.kept_in_package() || self.sound_mouths_shared(id)?) {
                return Ok(self.sound_mouth_given(id, range, permutation)?.or(stored));
            }
            return Ok(drawn.or(stored));
        }
        match drawn {
            Some(drawn) => Ok(drawn.iter().any(|&open| open != 0).then_some(drawn)),
            None => self.sound_mouth_given(id, range, permutation),
        }
    }

    /// The curve and the facial sequence the file has for permutation
    /// `permutation` of range `range` of sound `id`: either may be empty.
    pub(in crate::app) fn sound_mouth_held(&mut self, id: TagId, range: usize, permutation: usize) -> Result<(Vec<u8>, Vec<u8>), SoundError> {
        let (header, p) = self.sound_take(id, range, permutation)?;
        let mut files = self.shown_raw_files()?;
        let l = self.audition.loaded.as_ref().expect("loaded");
        let held = l.gestalt.mouth_held(&header, &p, &mut Raw(&mut files));
        let held = held.map_err(|e| SoundError::Failed(e.to_string()))?;
        Ok(held.map(|(span, facial)| (span.curve, facial)).unwrap_or_default())
    }

    /// The header of sound `id` and one of its permutations.
    fn sound_take(&mut self, id: TagId, range: usize, permutation: usize) -> Result<(tags::sound::SoundHeader, Permutation), SoundError> {
        self.ensure_sound(id)?;
        let l = self.audition.loaded.as_ref().expect("loaded");
        let takes = l.sound.ranges.get(range).ok_or_else(|| SoundError::Failed(format!("no pitch range {range}")))?;
        let p = takes.permutations.get(permutation);
        let p = *p.ok_or_else(|| SoundError::Failed(format!("no permutation {permutation} in range {range}")))?;
        Ok((l.header.clone(), p))
    }

    /// Where permutation `permutation` of range `range` of sound `id` keeps
    /// its mouth curve, with the sound's header and the permutation, for a
    /// write: the file's own bytes, never an edit's. `None` when unvoiced.
    pub(in crate::app) fn sound_mouth_place(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Option<(tags::sound::MouthSpan, Permutation)>, SoundError> {
        let (header, p) = self.sound_take(id, range, permutation)?;
        let mut files = self.shown_raw_files()?;
        let l = self.audition.loaded.as_ref().expect("loaded");
        let span = l
            .gestalt
            .mouth_span(&header, &p, &mut Raw(&mut files))
            .map_err(|e| SoundError::Failed(e.to_string()))?;
        Ok(span.map(|s| (s, p)))
    }

    /// The cache file sound `id` has its mouths in, when it came with any.
    pub(in crate::app) fn sound_mouths_file(&mut self, id: TagId) -> Result<Option<map::ResourceFile>, SoundError> {
        self.ensure_sound(id)?;
        let l = self.audition.loaded.as_ref().expect("loaded");
        let own = l.gestalt.extra_infos.get(usize::from(l.header.extra_info));
        Ok(own.map(|e| e.pointer.file))
    }

    /// The curve as the file stores it ([`Self::sound_mouth`] without the
    /// redrawn and the given ones).
    pub(in crate::app) fn sound_mouth_stored(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Option<Arc<[u8]>>, SoundError> {
        self.ensure_sound(id)?;
        let (header, p) = {
            let l = self.audition.loaded.as_ref().expect("loaded");
            if let Some(m) = l.mouths.get(&(range, permutation)) {
                return Ok(m.clone());
            }
            let p = *l
                .sound
                .ranges
                .get(range)
                .ok_or_else(|| SoundError::Failed(format!("no pitch range {range}")))?
                .permutations
                .get(permutation)
                .ok_or_else(|| {
                    SoundError::Failed(format!("no permutation {permutation} in range {range}"))
                })?;
            (l.header.clone(), p)
        };
        let mut files = self.shown_raw_files()?;
        let curve = {
            let l = self.audition.loaded.as_ref().expect("loaded");
            l.gestalt
                .mouth_curve(&header, &p, &mut Raw(&mut files))
                .map_err(|e| SoundError::Failed(e.to_string()))?
                .map(|v| v.into())
        };
        if let Some(l) = self.audition.loaded.as_mut() {
            l.mouths.insert((range, permutation), curve.clone());
        }
        Ok(curve)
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
        let info = self.sound_info(id)?;
        let mut rows = Vec::new();
        for (range, perms) in info.ranges.iter().enumerate() {
            for (permutation, perm) in perms.iter().enumerate() {
                let levels = self
                    .sound_clip(id, range, permutation)
                    .map(|c| audio::meter::measure(&c.pcm, c.channels, c.rate))
                    .map_err(|e| e.to_string());
                let mouth_ticks = self
                    .sound_mouth(id, range, permutation)
                    .ok()
                    .flatten()
                    .map(|m| m.len());
                rows.push(SoundRow {
                    range,
                    permutation,
                    encoded_bytes: perm.encoded_bytes,
                    levels,
                    mouth_ticks,
                });
            }
        }
        Ok(rows)
    }

    /// Play a permutation from `from_ms`, repeating `region_ms` (`[start,
    /// end)` in milliseconds of the clip) until stopped when given: the
    /// Sound window's loop, and `sound.play`'s `loop`.
    pub fn sound_play_region(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        from_ms: u64,
        region_ms: Option<(u64, u64)>,
    ) -> Result<Started, SoundError> {
        let clip = self.sound_clip(id, range, permutation)?;
        let out = self.audition.output()?;
        let rate = out.rate();
        let frame = |ms: u64| (ms.saturating_mul(u64::from(rate)) / 1000) as usize;
        out.play_looped(
            clip.stereo(rate).into(),
            frame(from_ms),
            region_ms.map(|(s, e)| (frame(s), frame(e))),
        );
        let output = out.name();
        self.audition.draft = None;
        self.audition.now = Some((id, range, permutation));
        Ok(Started {
            frames: clip.frames(),
            rate: clip.rate,
            channels: clip.channels,
            duration_ms: clip.duration_ms(),
            from_ms,
            output,
        })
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

    /// Plays a clip that is not a tag of the map (the Announcer panel's
    /// line) through the same output, replacing what plays.
    pub fn sound_play_clip(&mut self, clip: &Clip) -> Result<Started, SoundError> {
        let out = self.audition.output()?;
        let rate = out.rate();
        out.play(clip.stereo(rate).into(), 0);
        let output = out.name();
        self.audition.draft = None;
        self.audition.now = None;
        Ok(Started {
            frames: clip.frames(),
            rate: clip.rate,
            channels: clip.channels,
            duration_ms: clip.duration_ms(),
            from_ms: 0,
            output,
        })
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

    /// Every `snd!` of the shown map, in tag order, with its class: one
    /// pass over the map's headers (20 bytes each), nothing decoded. A
    /// header that does not read is left out.
    pub fn sound_tags(&self) -> Result<Vec<SoundTag>, SoundError> {
        let mut map = self.open_shown_map()?;
        let ids: Vec<(TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"snd!")
            .map(|t| (t.id, t.name.clone().unwrap_or_default()))
            .collect();
        Ok(ids
            .into_iter()
            .filter_map(|(id, name)| {
                let h = tags::sound::read_header(&mut map, id).ok()?;
                Some(SoundTag {
                    id,
                    name,
                    class: h.class,
                    ms: h.max_play_time,
                })
            })
            .collect())
    }
}
