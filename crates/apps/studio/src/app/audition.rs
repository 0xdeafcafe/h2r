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
//! `TARGET_MS`) still plays out.
//!
//! The window ([`crate::ui`]'s Sound window) and the agent API
//! (`sound.read`, `sound.play`, `sound.stop`, `sound.mouth`) both go
//! through the `App` methods here, so they are one path.
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use audio::sink::{AudioSink, NullSink, SinkStats};
use map::TagId;
use tags::sound::{
    Gestalt, Permutation, Sound, SoundHeader,
};

use super::App;

// The decoder is the `sound-clips` crate's; Studio keeps the output and
// the playback.
pub use sound_clips::{
    Clip, ClipError as SoundError, NEEDS_EXECUTABLE, Raw, decode, decode_permutation,
    load_tables, needs_executable,
};
#[cfg(test)]
pub(crate) use sound_clips::Raw as raw;

#[path = "audition_stream.rs"]
pub mod stream;
#[path = "audition_read.rs"]
mod read;
pub use read::{HeldRead, SoundRead};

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
    pub const TARGET_MS: u32 = 60;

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

enum Cmd {
    Play { samples: Arc<[f32]>, from: usize, region: Option<(usize, usize)> },
    Stream(Box<dyn stream::Source>),
    Stop,
}

/// What the audio thread is playing.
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

#[derive(Default)]
struct Shared {
    playing: AtomicBool,
    /// The frame being heard, at the sink's rate; a stream's own place.
    position: AtomicU64,
    /// Counts what was asked to play, so who asked knows whether it is
    /// still theirs.
    turn: AtomicU64,
}

/// A headless sink: a `NullSink` whose device time is the wall clock.
struct Paced {
    sink: NullSink,
    last: Instant,
    owed: f64,
}

impl Paced {
    fn new(rate: u32) -> Self {
        Self {
            sink: NullSink::new(rate, 1 << 15),
            last: Instant::now(),
            owed: 0.0,
        }
    }
}

impl AudioSink for Paced {
    fn sample_rate(&self) -> u32 {
        self.sink.sample_rate()
    }
    fn queued_frames(&self) -> usize {
        self.sink.queued_frames()
    }
    fn free_frames(&self) -> usize {
        self.sink.free_frames()
    }
    fn write(&mut self, samples: &[f32]) -> usize {
        self.sink.write(samples)
    }
    fn stats(&self) -> SinkStats {
        self.sink.stats()
    }
    fn maintain(&mut self) {
        let now = Instant::now();
        self.owed +=
            now.duration_since(self.last).as_secs_f64() * f64::from(self.sink.sample_rate());
        self.last = now;
        let n = (self.owed as usize).min(self.sink.queued_frames());
        self.owed -= n as f64;
        if n > 0 {
            self.sink.advance(n);
        }
    }
}

/// The audio thread and the way to it.
pub struct Output {
    tx: Option<mpsc::Sender<Cmd>>,
    shared: Arc<Shared>,
    rate: u32,
    name: &'static str,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Output {
    /// The system's default output device.
    pub fn device() -> Result<Self, SoundError> {
        Self::spawn("device", || {
            audio::output::DeviceSink::open_default()
                .map(|s| Box::new(s) as Box<dyn AudioSink>)
                .map_err(|e| format!("no audio output: {e}"))
        })
    }

    /// A headless sink at `rate` Hz that plays in real time to nowhere.
    pub fn paced_null(rate: u32) -> Result<Self, SoundError> {
        Self::spawn("headless", move || {
            Ok(Box::new(Paced::new(rate)) as Box<dyn AudioSink>)
        })
    }

    fn spawn(
        name: &'static str,
        open: impl FnOnce() -> Result<Box<dyn AudioSink>, String> + Send + 'static,
    ) -> Result<Self, SoundError> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let thread_shared = shared.clone();
        let join = std::thread::Builder::new()
            .name("audition".into())
            .spawn(move || match open() {
                Ok(sink) => {
                    let _ = ready_tx.send(Ok(sink.sample_rate()));
                    run(rx, thread_shared, sink);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| SoundError::Failed(format!("the audio thread did not start: {e}")))?;
        let rate = ready_rx
            .recv()
            .map_err(|_| SoundError::Failed("the audio thread stopped".into()))?
            .map_err(SoundError::Failed)?;
        Ok(Self {
            tx: Some(tx),
            shared,
            rate,
            name,
            join: Some(join),
        })
    }

    /// The sink's rate, Hz.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    fn send(&self, cmd: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    /// Play `samples` (stereo at [`Self::rate`]) from frame `from`,
    /// replacing what plays.
    pub fn play(&self, samples: Arc<[f32]>, from: usize) {
        self.play_looped(samples, from, None);
    }

    /// [`Self::play`], repeating frames `region` until stopped.
    pub fn play_looped(&self, samples: Arc<[f32]>, from: usize, region: Option<(usize, usize)>) {
        self.begin(from as u64);
        self.send(Cmd::Play { samples, from, region });
    }

    fn begin(&self, from: u64) -> u64 {
        self.shared.position.store(from, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
        self.shared.turn.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Play what `source` makes, replacing what plays: its turn, for
    /// [`Self::heard`].
    pub fn stream(&self, source: Box<dyn stream::Source>) -> u64 {
        let turn = self.begin(source.at());
        self.send(Cmd::Stream(source));
        turn
    }

    /// The place of the stream of `turn` being heard; `None` once it has
    /// ended, or something else plays.
    pub fn heard(&self, turn: u64) -> Option<u64> {
        (self.playing() && self.shared.turn.load(Ordering::Relaxed) == turn).then(|| self.position())
    }

    pub fn stop(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        self.send(Cmd::Stop);
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    /// The frame being heard, at [`Self::rate`].
    pub fn position(&self) -> u64 {
        self.shared.position.load(Ordering::Relaxed)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop.
        self.tx = None;
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run(rx: mpsc::Receiver<Cmd>, shared: Arc<Shared>, mut sink: Box<dyn AudioSink>) {
    let mut playback: Option<Now> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(Cmd::Play { samples, from, region }) => {
                playback = Some(Now::Clip(Playback::looped(samples, from, region)));
                shared.playing.store(true, Ordering::Relaxed);
            }
            Ok(Cmd::Stream(source)) => {
                playback = Some(Now::Stream(stream::Streaming::new(source, sink.sample_rate())));
                shared.playing.store(true, Ordering::Relaxed);
            }
            Ok(Cmd::Stop) => {
                playback = None;
                shared.playing.store(false, Ordering::Relaxed);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        sink.maintain();
        if let Some(p) = &mut playback {
            let (at, ended) = p.step(&mut *sink);
            shared.position.store(at, Ordering::Relaxed);
            if ended {
                playback = None;
                shared.playing.store(false, Ordering::Relaxed);
            }
        }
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
    gestalt: Gestalt,
    sound: Sound,
    clips: HashMap<(usize, usize), Arc<Clip>>,
    /// Mouth curves, one per permutation read (`None` is unvoiced).
    mouths: HashMap<(usize, usize), Option<Arc<[u8]>>>,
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
    /// The reads off the UI thread (`audition_read`).
    reads: read::Reads,
    now: Option<(TagId, usize, usize)>,
    draft: Option<(String, String, Option<usize>, bool)>,
    /// The mouth curves redrawn and not yet saved (`app::sound_mouth`).
    pub(super) mouth: super::sound_mouth::Edits,
    /// The music editor's remixes and decoded pieces (`app::music`).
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

    /// Whether a sound is being read off the UI thread: the window keeps
    /// drawing until it lands (`audition_read`).
    pub fn is_reading(&self) -> bool {
        self.reads.busy()
    }

    fn output(&mut self) -> Result<&Output, SoundError> {
        if self.output.is_none() {
            self.output = Some(if self.headless {
                Output::paced_null(48000)?
            } else {
                Output::device()?
            });
        }
        Ok(self.output.as_ref().expect("opened"))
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
    pub(super) fn sound_key(&self, id: TagId) -> (String, TagId) {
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

    fn ensure_sound(&mut self, id: TagId) -> Result<(), SoundError> {
        let key = self.sound_key(id);
        self.wait_for_read(&key);
        if self.audition.loaded.as_ref().is_some_and(|l| l.key == key) {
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
        let mut map = self.open_shown_map()?;
        let failed = |e: tags::Error| SoundError::Failed(e.to_string());
        let header = tags::sound::read_header(&mut map, id).map_err(failed)?;
        // Another sound of the same map shares its gestalt: keep it, so a
        // run over many sounds (sound.measure's reference set) reads it
        // once.
        let gestalt = match self.audition.loaded.take() {
            Some(l) if l.key.0 == key.0 => l.gestalt,
            _ => Gestalt::read(&mut map).map_err(failed)?,
        };
        let sound = gestalt.resolve(&header).map_err(failed)?;
        self.audition.loaded = Some(Loaded {
            key,
            header,
            gestalt,
            sound,
            clips: HashMap::new(),
            mouths: HashMap::new(),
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

    /// The codec tables, from the source's executable (read once per
    /// source).
    fn sound_tables(&mut self) -> Result<Arc<wma::Tables>, SoundError> {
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
        let mut files = self.shown_raw_files()?;
        let clip = {
            let l = self.audition.loaded.as_ref().expect("loaded");
            decode_permutation(
                &header,
                &l.gestalt,
                &p,
                &mut Raw(&mut files),
                tables.as_deref(),
            )?
        };
        let clip = Arc::new(clip);
        if let Some(l) = self.audition.loaded.as_mut() {
            l.clips.insert((range, permutation), clip.clone());
        }
        Ok(clip)
    }

    /// The mouth curve of permutation `permutation` of pitch range `range`
    /// of sound `id`: one jaw-aperture byte per 30 Hz tick
    /// ([`tags::sound::MOUTH_HZ`]), read from the sound's extra-info
    /// resource, or the one the package Studio saves to gives a permutation
    /// that came without. `Ok(None)` when it has neither. Read once, then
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
            // The package's copy, for one in a shared cache.
            if drawn.is_none() && self.sound_mouths_shared(id)? {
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
    pub(super) fn sound_mouth_held(&mut self, id: TagId, range: usize, permutation: usize) -> Result<(Vec<u8>, Vec<u8>), SoundError> {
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
    pub(super) fn sound_mouth_place(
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
    pub(super) fn sound_mouths_file(&mut self, id: TagId) -> Result<Option<map::ResourceFile>, SoundError> {
        self.ensure_sound(id)?;
        let l = self.audition.loaded.as_ref().expect("loaded");
        let own = l.gestalt.extra_infos.get(usize::from(l.header.extra_info));
        Ok(own.map(|e| e.pointer.file))
    }

    /// The curve as the file stores it ([`Self::sound_mouth`] without the
    /// redrawn and the given ones).
    pub(super) fn sound_mouth_stored(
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

    /// Plays what `source` makes (the sound editor's mixer), replacing what
    /// plays: its turn, for [`Audition::heard`].
    pub(super) fn sound_stream(&mut self, source: Box<dyn stream::Source>) -> Result<u64, SoundError> {
        let turn = self.audition.output()?.stream(source);
        self.audition.draft = None;
        self.audition.now = None;
        Ok(turn)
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
            super::assets::CopyRefusal::Params(m) | super::assets::CopyRefusal::Refused(m) => SoundError::Refused(m),
            super::assets::CopyRefusal::Failed(m) => SoundError::Failed(m),
        };
        let sound = super::sound_edit::open(&self.data_root(), package, source).map_err(error)?;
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
