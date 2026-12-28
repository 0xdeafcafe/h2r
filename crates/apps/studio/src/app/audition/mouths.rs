//! What the sound page and the Lips screen read of a sound besides its
//! audio: the mouth curves and the levels of its takes, and which sounds the
//! level has; and what they play besides a take from a place to its end.

use std::sync::Arc;

use map::TagId;
use tags::sound::Permutation;

use super::super::App;
use super::{Clip, Raw, SoundError, Started};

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

/// A take of a sound, as a read of the disc is told from another.
pub(super) fn place_of(id: TagId, range: usize, permutation: usize) -> u64 {
    (u64::from(id.0) << 32) | ((range as u64 & 0xffff) << 16) | (permutation as u64 & 0xffff)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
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
        let l = self.audition.loaded.as_ref().expect("loaded");
        let held = self.disc().read(("mouth held", place_of(id, range, permutation)), || {
            let mut files = self.shown_raw_files()?;
            l.gestalt.mouth_held(&header, &p, &mut Raw(&mut files)).map_err(|e| e.to_string())
        })?;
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
        let l = self.audition.loaded.as_ref().expect("loaded");
        let span = self.disc().read(("mouth place", place_of(id, range, permutation)), || {
            let mut files = self.shown_raw_files()?;
            l.gestalt.mouth_span(&header, &p, &mut Raw(&mut files)).map_err(|e| e.to_string())
        })?;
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
        let curve: Option<Arc<[u8]>> = {
            let l = self.audition.loaded.as_ref().expect("loaded");
            let read = self.disc().read(("mouth", place_of(id, range, permutation)), || {
                let mut files = self.shown_raw_files()?;
                l.gestalt.mouth_curve(&header, &p, &mut Raw(&mut files)).map_err(|e| e.to_string())
            });
            read?.map(Into::into)
        };
        if let Some(l) = self.audition.loaded.as_mut() {
            l.mouths.insert((range, permutation), curve.clone());
        }
        Ok(curve)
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
        self.sound_play_at_speed(id, range, permutation, from_ms, region_ms, 1.0)
    }

    /// Play a tag at another speed while keeping seeks and the displayed
    /// playhead in the source clip's time.
    pub(crate) fn sound_play_at_speed(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        from_ms: u64,
        region_ms: Option<(u64, u64)>,
        speed: f32,
    ) -> Result<Started, SoundError> {
        let clip = self.sound_clip(id, range, permutation)?;
        let out = self.audition.output()?;
        let rate = (out.rate() as f32 / speed).round().max(1.0) as u32;
        let frame = |ms: u64| (ms.saturating_mul(u64::from(rate)) / 1000) as usize;
        out.play_looped(
            clip.stereo(rate).into(),
            frame(from_ms),
            region_ms.map(|(s, e)| (frame(s), frame(e))),
        );
        let output = out.name();
        self.audition.draft = None;
        self.audition.now = Some((id, range, permutation));
        self.audition.clip_clock = Some(rate);
        Ok(Started {
            frames: clip.frames(),
            rate: clip.rate,
            channels: clip.channels,
            duration_ms: clip.duration_ms(),
            from_ms,
            output,
        })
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

    /// Every `snd!` of the shown map, in tag order, with its class: one
    /// pass over the map's headers (20 bytes each), nothing decoded. A
    /// header that does not read is left out.
    pub fn sound_tags(&self) -> Result<Vec<SoundTag>, SoundError> {
        Ok(self.sound_headers()?.into_iter().map(|(id, name, header)| SoundTag {
            id, name, class: header.class, ms: header.max_play_time,
        }).collect())
    }

    /// The disc headers only. No raw resources or samples are loaded.
    pub(in crate::app) fn sound_headers(&self) -> Result<Vec<(TagId, String, tags::sound::SoundHeader)>, SoundError> {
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
                Some((id, name, h))
            })
            .collect())
    }

    /// The levels and the mouth of every take of sound `id`, each measured on
    /// its decoded audio.
    pub(super) fn measured_rows(&mut self, id: TagId) -> Result<Vec<SoundRow>, SoundError> {
        let info = self.sound_info(id)?;
        let mut rows = Vec::new();
        for (range, perms) in info.ranges.iter().enumerate() {
            for (permutation, perm) in perms.iter().enumerate() {
                let levels = self
                    .sound_clip(id, range, permutation)
                    .map(|c| audio::meter::measure(&c.pcm, c.channels, c.rate))
                    .map_err(|e| e.to_string());
                let mouth_ticks = self.sound_mouth(id, range, permutation).ok().flatten().map(|m| m.len());
                rows.push(SoundRow { range, permutation, encoded_bytes: perm.encoded_bytes, levels, mouth_ticks });
            }
        }
        Ok(rows)
    }
}
