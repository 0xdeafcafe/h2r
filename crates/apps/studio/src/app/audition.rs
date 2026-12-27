//! Sound audition: decode a `snd!` tag's permutations, play them through
//! the host's audio output, show their waveform, and read their mouth
//! curves. docs/apps/studio/rich-editors.md, "Sounds and facial animation"
//! (slices A1 and A2).
//!
//! **What plays.** A sound's permutation is the concatenation of its
//! chunks' encoded bytes ([`tags::sound::Gestalt::read_encoded`], over the
//! map's raw-resource files as [`App::shown_raw_files`] names them).
//! [`decode`] turns them into 16-bit PCM by the sound's own header:
//!
//! - Xbox ADPCM, mono or stereo (`audio::adpcm`), at the header's rate;
//! - a codec stream (WMA in ASF framing), through `wma`, which needs the
//!   game's executable for its tables ([`NEEDS_EXECUTABLE`] without it,
//!   [`wma::VerifiedImage`] verifying it with). Its output is stereo at
//!   44.1 kHz, as `h2 sound` writes it.
//!
//! Any other compression is refused by name; nothing is guessed.
//!
//! **How it plays.** [`Output`] owns an audio thread. The thread opens the
//! sink (`audio::output::DeviceSink` is not `Send`, so it is opened where
//! it lives), keeps about [`Playback::TARGET_MS`] of audio queued in it and
//! publishes the position. [`Output::paced_null`] stands a headless sink
//! (`audio::sink::NullSink`, advanced by the wall clock) in for the
//! device. The device is opened on the first play, never at start-up, and
//! a machine without one gets [`SoundError::Failed`] with the reason, not
//! silence. A stop ends the feed; what the sink already queued (under
//! `TARGET_MS`) still plays out. The browser's [`Output`] has no thread and
//! is fed once a frame (`app/browser/audition_output.rs`).
//!
//! The window ([`crate::ui`]'s Sound window) and the agent API
//! (`sound.read`, `sound.play`, `sound.stop`, `sound.mouth`) both go
//! through the `App` methods here, so they are one path.
use std::collections::HashMap;
use std::sync::Arc;

use audio::sink::AudioSink;
use map::TagId;
use sound_edit::Wave;
use tags::sound::{Gestalt, Sound, SoundHeader};

use super::App;
use super::tag_doc::TagDoc;

// The decoder is the `sound-clips` crate's; Studio keeps the output and
// the playback.
pub use sound_clips::{
    Clip, ClipError as SoundError, NEEDS_EXECUTABLE, Raw, decode, decode_permutation,
    load_tables, needs_executable,
};
#[cfg(test)]
pub(crate) use sound_clips::Raw as raw;

mod mouths;
#[cfg(feature = "native")]
mod native;
#[cfg(feature = "native")]
mod output;
#[cfg(not(feature = "native"))]
#[path = "browser/audition_output.rs"]
mod output;
#[path = "audition_stream.rs"]
pub mod stream;
#[cfg(feature = "native")]
#[path = "audition_read.rs"]
mod read;
#[cfg(not(feature = "native"))]
#[path = "browser/audition_read.rs"]
mod read;
#[cfg(feature = "native")]
pub use native::{HeldSound, HeldTake};
pub use mouths::{SoundRow, SoundTag};
pub use output::Output;
#[cfg(feature = "native")]
pub use read::HeldRead;
pub use read::SoundRead;

/// Feeds one clip's samples (interleaved stereo at the sink's rate) to a
/// sink, keeping [`Self::TARGET_MS`] of them queued. With a loop region it
/// plays to the region's end and starts the region again until stopped.
pub struct Playback {
    samples: Arc<[f32]>,
    /// Frames handed to the sink, as a place in the clip.
    at: usize,
    /// The frames `[start, end)` that repeat, if any.
    region: Option<(usize, usize)>,
}

impl Playback {
    /// The page feeds its sink once a frame, not from a thread.
    pub const TARGET_MS: u32 = if cfg!(feature = "native") { 60 } else { 200 };

    /// Start at frame `from` (clamped to the end).
    pub fn new(samples: Arc<[f32]>, from: usize) -> Self {
        Self::looped(samples, from, None)
    }

    /// Start at frame `from`, repeating frames `region` (`[start, end)`,
    /// clamped to the clip; an empty one does not loop).
    pub fn looped(samples: Arc<[f32]>, from: usize, region: Option<(usize, usize)>) -> Self {
        let frames = samples.len() / 2;
        let region = region
            .map(|(s, e)| (s.min(frames), e.min(frames)))
            .filter(|(s, e)| s < e);
        let at = from.min(region.map_or(frames, |r| r.1));
        Self { samples, at, region }
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    fn end(&self) -> usize {
        self.region.map_or(self.frames(), |r| r.1)
    }

    /// Every frame is with the sink (some may still be queued there). A
    /// loop is never done.
    pub fn done(&self) -> bool {
        self.region.is_none() && self.at >= self.frames()
    }

    /// Top the sink's queue up; returns the frames written.
    pub fn feed(&mut self, sink: &mut dyn AudioSink) -> usize {
        let target = (u64::from(sink.sample_rate()) * u64::from(Self::TARGET_MS) / 1000) as usize;
        let mut want = target
            .saturating_sub(sink.queued_frames())
            .min(sink.free_frames());
        let mut written = 0;
        while want > 0 {
            if self.at >= self.end() {
                match self.region {
                    Some((start, _)) => self.at = start,
                    None => break,
                }
            }
            let n = want.min(self.end() - self.at);
            let put = sink.write(&self.samples[self.at * 2..(self.at + n) * 2]);
            self.at += put;
            written += put;
            want -= put;
            if put < n {
                break;
            }
        }
        written
    }

    /// The frame being heard: those written, less those still queued
    /// (inside a loop, counted back round the region).
    pub fn position(&self, sink: &dyn AudioSink) -> usize {
        let queued = sink.queued_frames();
        match self.region {
            Some((start, end)) if self.at < start + queued && self.at >= start => {
                let back = (start + queued - self.at) % (end - start);
                if back == 0 { start } else { end - back }
            }
            _ => self.at.saturating_sub(queued),
        }
    }
}

/// The decoded clip as a wave.
pub fn wave_of(clip: &Clip) -> Wave {
    Wave {
        channels: clip.channels,
        rate: clip.rate,
        pcm: clip.pcm.to_vec(),
    }
}

/// The peak of each of `n` even slices of `pcm`, as 0 to 255.
pub fn envelope(pcm: &[i16], n: usize) -> Vec<u8> {
    if pcm.is_empty() || n == 0 {
        return vec![0; n];
    }
    (0..n)
        .map(|i| {
            let (a, b) = (i * pcm.len() / n, ((i + 1) * pcm.len() / n).max(i * pcm.len() / n + 1));
            let peak = pcm[a..b.min(pcm.len())].iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            (u32::from(peak) * 255 / 32768) as u8
        })
        .collect()
}

/// The `snd!` called `path` in the document (any case).
pub fn sound_named(doc: &TagDoc, path: &str) -> Option<TagId> {
    let path = path.strip_prefix("snd!:").unwrap_or(path);
    doc.tags()
        .iter()
        .find(|t| t.group.0 == *b"snd!" && t.name.eq_ignore_ascii_case(path))
        .map(|t| t.id)
}

/// What an output is playing.
enum Now {
    Clip(Playback),
    Stream(stream::Streaming),
}

impl Now {
    /// Feeds the sink: the place being heard, and whether that was the end.
    fn step(&mut self, sink: &mut dyn AudioSink) -> (u64, bool) {
        let (at, done) = match self {
            Now::Clip(p) => {
                p.feed(sink);
                (p.position(sink) as u64, p.done())
            }
            Now::Stream(s) => {
                s.feed(sink);
                (s.position(sink), s.done())
            }
        };
        (at, done && sink.queued_frames() == 0)
    }
}

/// A sound's header and permutations, as `sound.read` lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundInfo {
    pub sample_rate: Option<u32>,
    pub encoding: String,
    pub compression: String,
    pub max_play_time_ms: u32,
    /// The header's flags (`+0`) and class (`+2`).
    pub flags: u16,
    pub class: u8,
    /// The gestalt's playback row the header names (gain, pitch,
    /// distances), if it has one.
    pub playback: Option<tags::sound::Playback>,
    /// Pitch ranges, each its permutations.
    pub ranges: Vec<Vec<PermInfo>>,
    /// Each pitch range's import name, if the map has its text.
    pub range_names: Vec<Option<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PermInfo {
    /// Its import name (the file it was made from), if the map has the
    /// text.
    pub name: Option<String>,
    pub encoded_bytes: u32,
    pub chunks: usize,
    /// The permutation's gain, dB, and skip fraction (0 to 1).
    pub gain_db: i8,
    pub skip_fraction: f32,
}

/// A sound's header and permutations as [`SoundInfo`] lists them; `text` is
/// a string ID's text in the map the gestalt is from.
fn info_of(header: &SoundHeader, gestalt: &Gestalt, sound: &Sound, text: impl Fn(u32) -> Option<String>) -> SoundInfo {
    let name = |bytes: &[u8; 8]| gestalt.import_name(bytes).and_then(&text).filter(|s| !s.is_empty());
    SoundInfo {
        sample_rate: header.sample_rate.hz(),
        encoding: format!("{:?}", header.encoding),
        compression: format!("{:?}", header.compression),
        max_play_time_ms: header.max_play_time,
        flags: header.flags,
        class: header.class,
        playback: gestalt.playbacks.get(usize::from(header.playback_index)).copied(),
        range_names: sound.ranges.iter().map(|r| name(&r.range.raw)).collect(),
        ranges: sound
            .ranges
            .iter()
            .map(|r| {
                r.permutations
                    .iter()
                    .map(|p| PermInfo {
                        name: name(&p.raw),
                        encoded_bytes: p.encoded_size,
                        chunks: gestalt.chunks_of(p).len(),
                        gain_db: p.gain_db(),
                        skip_fraction: p.skip_fraction(),
                    })
                    .collect()
            })
            .collect(),
    }
}

/// What is playing and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayState {
    pub playing: bool,
    pub tag: Option<TagId>,
    pub range: usize,
    pub permutation: usize,
    pub position_ms: u64,
    /// `device` or `headless`, once an output is open.
    pub output: Option<&'static str>,
}

/// A started play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub frames: usize,
    pub rate: u32,
    pub channels: u16,
    pub duration_ms: u64,
    pub from_ms: u64,
    pub output: &'static str,
}

/// A sound read from the map: what is needed to decode its permutations.
struct Loaded {
    /// The source and map it was read from, and the tag.
    key: (String, TagId),
    header: SoundHeader,
    gestalt: Arc<Gestalt>,
    sound: Sound,
    clips: HashMap<(usize, usize), Arc<Clip>>,
    /// Mouth curves, one per permutation read (`None` is unvoiced).
    mouths: HashMap<(usize, usize), Option<Arc<[u8]>>>,
    /// Every take of it is here, or does not read ([`App::sound_read_all`]).
    #[cfg(not(feature = "native"))]
    whole: bool,
}

/// The audition's state in the [`App`].
#[derive(Default)]
pub struct Audition {
    output: Option<Output>,
    /// Play to a headless sink instead of the device (tests, and a host
    /// with no audio).
    pub headless: bool,
    /// The codec tables, and the source they were read for.
    tables: Option<(String, Arc<wma::Tables>)>,
    loaded: Option<Loaded>,
    /// The sounds read before it, the newest last. What goes over the parts of
    /// a looping sound needs them by turns, and the disc answers one at a time.
    #[cfg(not(feature = "native"))]
    aside: Vec<Loaded>,
    /// The reads the window does not wait for (`audition_read`).
    reads: read::Reads,
    now: Option<(TagId, usize, usize)>,
    draft: Option<(String, String, Option<usize>, bool)>,
    /// The mouth curves redrawn and not yet saved (`app::sound_mouth`).
    pub(super) mouth: super::sound_mouth::Edits,
    /// The takes replaced here, after their trim, by map, sound, range and
    /// permutation (`app::sound_replace`).
    pub(super) replaced: HashMap<(String, TagId, usize, usize), Arc<Wave>>,
    /// The music editor's remixes and decoded pieces (`app::music`).
    #[cfg(feature = "native")]
    pub(super) music: super::music::Music,
}

impl Audition {
    /// Whether a sound is playing: the window draws its playhead at full
    /// rate (`crate::perf::Redraw`).
    pub fn is_playing(&self) -> bool {
        self.output.as_ref().is_some_and(Output::playing)
    }

    /// The place of the stream of `turn` being heard ([`Output::heard`]).
    pub(super) fn heard(&self, turn: u64) -> Option<u64> {
        self.output.as_ref()?.heard(turn)
    }

    /// Whether a sound is being read: the window keeps drawing until it
    /// lands (`audition_read`).
    pub fn is_reading(&self) -> bool {
        self.reads.busy()
    }

    fn output(&mut self) -> Result<&Output, SoundError> {
        if self.output.is_none() {
            self.output = Some(self.open()?);
        }
        Ok(self.output.as_ref().expect("opened"))
    }

    #[cfg(feature = "native")]
    fn open(&self) -> Result<Output, SoundError> {
        if self.headless { Output::paced_null(48000) } else { Output::device() }
    }

    #[cfg(not(feature = "native"))]
    fn open(&self) -> Result<Output, SoundError> {
        Output::device()
    }

    /// What plays now.
    pub fn state(&self) -> PlayState {
        let (tag, range, permutation) = match self.now {
            Some((t, r, p)) => (Some(t), r, p),
            None => (None, 0, 0),
        };
        let (playing, position_ms, output) = match &self.output {
            Some(o) => (
                o.playing(),
                o.position() * 1000 / u64::from(o.rate().max(1)),
                Some(o.name()),
            ),
            None => (false, 0, None),
        };
        PlayState {
            playing,
            tag,
            range,
            permutation,
            position_ms,
            output,
        }
    }
}

impl App {
    fn ensure_sound(&mut self, id: TagId) -> Result<(), SoundError> {
        let key = self.sound_key(id);
        #[cfg(feature = "native")]
        self.wait_for_read(&key);
        if self.audition.loaded.as_ref().is_some_and(|l| l.key == key) {
            return Ok(());
        }
        #[cfg(not(feature = "native"))]
        if self.audition.bring_back(&key) {
            return Ok(());
        }
        let t = self
            .shown_tags()
            .tag(id)
            .ok_or_else(|| SoundError::Failed("no such tag".into()))?;
        if t.group.0 != *b"snd!" {
            return Err(SoundError::Refused(format!(
                "{} is not a sound (snd!)",
                tags::defs::fourcc_text(t.group)
            )));
        }
        // Another sound of the same map shares its gestalt: keep it, so a
        // run over many sounds (sound.measure's reference set) reads it
        // once.
        let kept = self.audition.loaded.as_ref().filter(|l| l.key.0 == key.0).map(|l| Arc::clone(&l.gestalt));
        let (header, fresh, sound) = self.disc().read(("sound", u64::from(id.0)), || {
            let mut map = self.open_shown_map()?;
            let header = tags::sound::read_header(&mut map, id).map_err(|e| e.to_string())?;
            let fresh = match &kept {
                Some(_) => None,
                None => Some(Gestalt::read(&mut map).map_err(|e| e.to_string())?),
            };
            let gestalt = kept.as_deref().or(fresh.as_ref()).expect("one of the two");
            let sound = gestalt.resolve(&header).map_err(|e| e.to_string())?;
            Ok((header, fresh, sound))
        })?;
        let gestalt = match fresh {
            Some(gestalt) => Arc::new(gestalt),
            None => kept.expect("kept"),
        };
        #[cfg(not(feature = "native"))]
        self.audition.set_aside();
        self.audition.loaded = Some(Loaded {
            key,
            header,
            gestalt,
            sound,
            clips: HashMap::new(),
            mouths: HashMap::new(),
            #[cfg(not(feature = "native"))]
            whole: false,
        });
        Ok(())
    }

    /// Tag `id`'s header and permutations.
    pub fn sound_info(&mut self, id: TagId) -> Result<SoundInfo, SoundError> {
        self.ensure_sound(id)?;
        let l = self.audition.loaded.as_ref().expect("loaded");
        let tags = self.shown_tags();
        Ok(info_of(&l.header, &l.gestalt, &l.sound, |id| tags.string(id).map(str::to_owned)))
    }

    /// The decoded audio of permutation `permutation` of pitch range
    /// `range` of sound `id` (decoded once, then kept).
    pub fn sound_clip(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Arc<Clip>, SoundError> {
        self.ensure_sound(id)?;
        let (header, p, wants_tables) = {
            let l = self.audition.loaded.as_ref().expect("loaded");
            if let Some(c) = l.clips.get(&(range, permutation)) {
                return Ok(c.clone());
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
            (l.header.clone(), p, needs_executable(&l.header))
        };
        let tables = if wants_tables {
            Some(self.sound_tables()?)
        } else {
            None
        };
        let l = self.audition.loaded.as_ref().expect("loaded");
        let take = (u64::from(id.0) << 32) | ((range as u64 & 0xffff) << 16) | (permutation as u64 & 0xffff);
        let encoded = self.disc().read(("sound clip", take), || {
            let mut files = self.shown_raw_files()?;
            l.gestalt.read_encoded(&p, &mut Raw(&mut files)).map_err(|e| e.to_string())
        })?;
        let clip = Arc::new(decode(&header, &encoded, tables.as_deref())?);
        if let Some(l) = self.audition.loaded.as_mut() {
            l.clips.insert((range, permutation), clip.clone());
        }
        Ok(clip)
    }

    /// Play a permutation from `from_ms` into it, replacing what plays.
    pub fn sound_play(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        from_ms: u64,
    ) -> Result<Started, SoundError> {
        let clip = self.sound_clip(id, range, permutation)?;
        let out = self.audition.output()?;
        let rate = out.rate();
        let samples: Arc<[f32]> = clip.stereo(rate).into();
        let from = (from_ms.saturating_mul(u64::from(rate)) / 1000) as usize;
        out.play(samples, from);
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

    /// Plays what `source` makes (the sound editor's mixer), replacing what
    /// plays: its turn, for [`Audition::heard`].
    pub(super) fn sound_stream(&mut self, source: Box<dyn stream::Source>) -> Result<u64, SoundError> {
        let turn = self.audition.output()?.stream(source);
        self.audition.draft = None;
        self.audition.now = None;
        Ok(turn)
    }

    /// Stop what plays; whether anything did.
    pub fn sound_stop(&mut self) -> bool {
        self.audition.draft = None;
        match &self.audition.output {
            Some(o) if o.playing() => {
                o.stop();
                true
            }
            _ => false,
        }
    }

    /// What plays now.
    pub fn sound_state(&self) -> PlayState {
        self.audition.state()
    }
}
