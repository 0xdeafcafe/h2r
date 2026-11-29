//! The host mixer as the table's host ([`TableHost`]): each started sound
//! becomes a voice in the shared `audio::Mixer`, playing the permutation
//! the table drew at the gain and pitch it drew, placed by the scene
//! (docs/engine/sound-instances.md, "Mixer feed").
//!
//! | Sound | Voice |
//! |---|---|
//! | one-shot | a `SoundBuffer` of the decoded clip ([`Clips::get`]); a clip still decoding starts late at the elapsed offset, or past [`LATE_LIMIT_MS`] plays from its stream, cut to the offset |
//! | loop track | an `audio::Stream` fed chunk by chunk ([`Clips::stream`]), [`STREAM_AHEAD_MS`] ahead; a segment that follows another queues behind it on the same stream, so a loop or a music track plays with no gap |
//!
//! Each frame the service hands the feed the tick's events in the table's
//! order, then the [`Scene`]; the feed then places every voice, ramps the
//! fading ones and pumps the streams: the guest frame's order (`0x21b0e0`,
//! `0x1290d0`, `0x128020`, `0x1282d0`, `0x21ee80`). The feed reads the
//! events and the scene, never the table, so the table's hash is the same
//! with it, with [`sim_sound::feed::NullTableHost`] or with nothing.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use audio::dsound::{Mode3d, PacketId, Source3d, Vec3};
use sim_sound::events::{TICKS_PER_SECOND, TableEvent};
use sim_sound::feed::{FeedKind, FeedVoice, FlatMix, Heard, Scene, TableHost, heard};
use sim_sound::instances::{Handle, SourceParams, TagIndex};
use sim_sound::owners::Reason;
use sound_clips::{ClipError, ClipKey, Got};

/// A clip still decoding when its sound starts plays from the elapsed
/// offset when it is ready; once it has pended this long, its stream plays
/// it instead, cut to the elapsed offset. A clip that ends before it is
/// ready is dropped and counted.
pub const LATE_LIMIT_MS: u32 = 250;
/// Voices the feed plays at once. A start past it is culled and counted;
/// the table runs the sound's ticks and callbacks all the same.
pub const MAX_VOICES: usize = 128;
/// How far ahead of the play cursor a track's stream is kept fed.
pub const STREAM_AHEAD_MS: u32 = 500;
/// The most a following segment may wait behind the one before it: the
/// table starts a segment on its predecessor's rounded end tick, so the
/// stream can run ahead of the sim. Past this the new segment is cut in
/// by the excess and the cut counted (`feed.seam_cuts`).
pub const SEAM_LEAD_MS: u32 = 2 * 1000 / TICKS_PER_SECOND;

/// Decoded clips for the feed: [`sound_clips::ClipSource`] in the game.
pub trait Clips: Send {
    /// The whole clip, or `Pending` while it decodes.
    fn get(&mut self, key: ClipKey) -> Result<Got, ClipError>;
    /// The clip a chunk at a time, for a track's stream.
    fn stream(&mut self, key: ClipKey) -> Result<Box<dyn Chunks>, ClipError>;
}

/// A permutation's samples in runs: [`sound_clips::ChunkReader`].
pub trait Chunks: Send {
    fn channels(&self) -> u16;
    fn rate(&self) -> u32;
    /// The next run of interleaved samples, `None` at the end.
    fn next_chunk(&mut self) -> Result<Option<Vec<i16>>, ClipError>;
}

impl Chunks for sound_clips::ChunkReader {
    fn channels(&self) -> u16 {
        self.channels
    }
    fn rate(&self) -> u32 {
        self.rate
    }
    fn next_chunk(&mut self) -> Result<Option<Vec<i16>>, ClipError> {
        sound_clips::ChunkReader::next_chunk(self).map(|c| c.map(|c| c.pcm))
    }
}

impl Clips for sound_clips::ClipSource {
    fn get(&mut self, key: ClipKey) -> Result<Got, ClipError> {
        sound_clips::ClipSource::get(self, key)
    }
    fn stream(&mut self, key: ClipKey) -> Result<Box<dyn Chunks>, ClipError> {
        sound_clips::ClipSource::stream(self, key).map(|r| Box::new(r) as Box<dyn Chunks>)
    }
}

/// The clip a started sound plays: its tag and the range and permutation
/// the table drew.
pub fn clip_key(tag: TagIndex, range: i8, permutation: i8) -> ClipKey {
    ClipKey { tag: map::TagId(tag.0), range: range as u8 as u16, permutation: permutation as u8 as u16 }
}

/// `0x21fa80` and `0x21e230`: clamp with `0x12aff0`, scale the
/// resulting fraction by 6400, subtract 6400 and truncate toward zero.
pub fn millibels(db: f32) -> i32 {
    if db.is_nan() {
        return audio::dsound::VOLUME_MIN_MB;
    }
    let fraction = ((db + 64.0) / 64.0).clamp(0.0, 1.0);
    (fraction * 6400.0 - 6400.0) as i32
}

/// `0x12ad30` measures the listener-relative vector, then `0x12ac20`
/// evaluates the linear ramp using the image's minimum and close constants.
fn distance_db(position: [f32; 3], bounds: [f32; 2], invert: bool) -> f32 {
    let [right, up, front] = position;
    let distance = ((front * front + right * right) + up * up).sqrt();
    let gain = super::gate::distance_gain_with_bounds(
        bounds.map(f32::to_bits),
        distance.to_bits(),
        0.001_f32.to_bits(),
        0.0001_f32.to_bits(),
        1.0_f32.to_bits(),
    );
    let gain = f32::from_bits(gain);
    // `0x12aeee`: source flag 9 complements the resulting linear gain.
    super::levels::gain_db(if invert { 1.0 - gain } else { gain })
}

/// Flat channel pairs from `0x2aefe0` and `0x2af450`. The driver owns
/// the three side/reverb mix-ins created at `0x21e7e4`.
fn flat_bins(mix: FlatMix, channels: u16) -> Vec<(u32, i32)> {
    let panner = |offset: usize| mix.panner_gains[(offset - 4) / 4];
    let stereo = channels == 2;
    let room = mix.common_db + mix.room_db;
    let speaker_pair = if mix.speakers { [0, 1] } else { [6, 7] };
    let mut bins = Vec::with_capacity(6);
    let mut pair = |bins_to_add: [u32; 2], db: f32| {
        bins.extend(bins_to_add.map(|bin| (bin, millibels(db))));
    };
    if mix.front_pair {
        let trim = panner(if mix.surround { 0x20 } else { 0x28 });
        pair(speaker_pair, mix.common_db + trim);
        bins.push((2, millibels(mix.common_db + panner(4) + if stereo { panner(0x18) } else { 0.0 })));
        if stereo {
            bins.push((2, millibels(mix.common_db + panner(4) + panner(0x18))));
        }
        for _ in 0..channels.min(2) {
            bins.push((10, millibels(mix.room_db + if stereo { panner(0x18) } else { 0.0 })));
        }
        return bins;
    }
    let trim = if !stereo { panner(0x14) } else if mix.untrimmed_stereo { 0.0 } else { panner(0x30) };
    let dry = mix.common_db + trim;
    if mix.surround {
        let front = panner(0xc);
        let back = panner(0x10);
        if front > -64.0 {
            pair(speaker_pair, dry + front);
        }
        if back > -64.0 {
            pair(if mix.speakers { [4, 5] } else { [8, 9] }, dry + back);
        }
    } else if mix.speakers {
        let front = panner(4);
        if front > -64.0 {
            pair(speaker_pair, dry + front);
        }
    } else {
        pair([mix.side_bins[0], mix.side_bins[1]], dry);
    }
    let send = if mix.speakers || mix.surround { 10 } else { mix.side_bins[2] };
    let room = room + if stereo && !mix.speakers && !mix.surround { panner(0x18) } else { 0.0 };
    for _ in 0..channels.min(2) {
        bins.push((send, millibels(room)));
    }
    bins
}

/// Halo 2's routing for a 3D submix: the crosstalk bins, the front pair then
/// the back pair, which the mixer weights by the source's direction
/// (docs/audio/dsound.md, "Positioned sound"). The I3DL2 send is left out:
/// the feed has no room to send to.
const SUBMIX_BINS: [(u32, i32); 4] = [(6, 0), (8, 0), (7, 0), (9, 0)];

/// Where a positioned sound is placed, as Halo 2 places it: the voice sends
/// to a 3D submix of its own, a mix-in on a host bin, and the submix holds
/// the position. That puts it where the mixer's binaural filter and the
/// spatial output's object slots look for positioned sound
/// (docs/audio/spatial-output.md). The submix is made with the first
/// position and goes when the sound stops being positioned.
///
/// Returns the voice's mix bins: its channels into the submix, mono-summed
/// (a stereo voice sends each channel at half), or `None` for a sound
/// that is not positioned, which plays through the plain stereo path.
fn route_bus(
    mixer: &mut audio::Mixer,
    bus: &mut Option<audio::MixInId>,
    spatial: Option<Source3d>,
    channels: u16,
    volume_mb: i32,
) -> Option<Vec<(u32, i32)>> {
    let Some(source) = spatial else {
        if let Some(id) = bus.take() {
            mixer.remove_mix_in(id);
        }
        return None;
    };
    let id = match *bus {
        Some(id) if mixer.mix_in(id).is_some() => id,
        _ => {
            let mut mix = audio::MixIn::new(0);
            mix.set_mix_bins(Some(SUBMIX_BINS.to_vec()));
            mix.play();
            let id = mixer.add_submix(mix);
            *bus = Some(id);
            id
        }
    };
    let mix = mixer.mix_in_mut(id)?;
    mix.set_source_3d(Some(source));
    mix.set_volume(volume_mb);
    let bin = mix.input_bin();
    let channels = channels.max(1);
    let share = (-2000.0 * f32::from(channels).log10()).round() as i32;
    Some(vec![(bin, share); usize::from(channels)])
}

/// The mixer listener's right, up and front axes, built as the mixer builds
/// them (right = top x front, up = front x right; `Listener::axes`). The
/// guest sets that listener to face +x (docs/audio/dsound.md, "Whose ears"),
/// not the default +z, so a head-relative position must be given in these
/// axes: `heard` answers right, up and front, and the mixer would read them
/// as x, y and z.
fn listener_axes(l: &audio::dsound::Listener) -> [[f32; 3]; 3] {
    const DEFAULT: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        (len.is_finite() && len > 0.0).then(|| v.map(|c| c / len))
    }
    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    }
    let v = |v: &Vec3| [v.x, v.y, v.z];
    let Some(front) = unit(v(&l.front)) else { return DEFAULT };
    let Some(right) = unit(cross(v(&l.top), front)) else { return DEFAULT };
    [right, cross(front, right), front]
}

/// A clip's rate shifted by a pitch in cents.
pub fn frequency(rate: u32, cents: f32) -> u32 {
    let f = f64::from(rate) * 2f64.powf(f64::from(cents) / 1200.0);
    if f.is_finite() { f.round().clamp(100.0, 200_000.0) as u32 } else { rate }
}

/// What the feed counts (`feed.*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeedCounters {
    /// Starts given a voice, playing or waiting for its clip.
    pub started: u64,
    /// Starts past [`MAX_VOICES`].
    pub culled: u64,
    /// Clips not ready inside [`LATE_LIMIT_MS`].
    pub clip_pending_dropped: u64,
    /// Clips the source refused by name (a codec stream with no tables).
    pub clip_refused: u64,
    /// Clips that failed to read or decode.
    pub clip_failed: u64,
    /// Chunks handed to the tracks' streams.
    pub streamed_chunks: u64,
    /// Following segments cut in by [`SEAM_LEAD_MS`]'s excess.
    pub seam_cuts: u64,
}

/// A voice as the mixer plays it, for tests and `audio.loops`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceView {
    pub frequency: u32,
    pub volume_mb: i32,
    /// Listener-relative right, up and front, for a positioned voice.
    pub position: Option<[f32; 3]>,
    /// The track stream it plays on, else a buffer.
    pub streamed: bool,
    /// Its clip is still decoding.
    pub waiting: bool,
    /// A buffer's play cursor, frames.
    pub cursor: f64,
}

#[derive(Clone, Copy, Debug)]
enum Plays {
    /// Its clip is decoding: started on `tick`.
    Waiting { key: ClipKey, tick: u32 },
    Buffer(audio::BufferId),
    /// A track stream, by its key in `MixerHost::tracks`.
    Track(u32),
}

#[derive(Clone, Copy, Debug)]
struct Voice {
    plays: Plays,
    /// The sound's tag datum, the range and permutation the table drew, and
    /// the loop and track that hold it.
    tag: u32,
    selection: (i8, i8),
    track: Option<(u32, u8)>,
    /// Channel gain in dB before the DirectSound clamp.
    base_db: Option<f32>,
    flat: Option<FlatMix>,
    pitch: f32,
    distance: [f32; 2],
    submix_distance: bool,
    source: SourceParams,
    /// A stop's ramp: since `tick`, over `ticks`.
    fade: Option<(u32, u32)>,
    /// Played out: a buffer is left to finish and swept.
    ended: bool,
    /// A buffer's 3D submix while it is positioned ([`route_bus`]).
    bus: Option<audio::MixInId>,
}

/// One segment waiting to be streamed: its reader and the frames cut from
/// its start at the seam.
struct Pending {
    chunks: Box<dyn Chunks>,
    cut: u64,
}

struct TrackStream {
    stream: audio::StreamId,
    channels: u16,
    rate: u32,
    /// Packets submitted and not yet played out, with their frames.
    queued: VecDeque<(PacketId, u64)>,
    readers: VecDeque<Pending>,
    /// The sounds playing on it, the latest last: it sets the volume.
    members: Vec<u32>,
    /// Played out with no follower: freed once it drains.
    draining: bool,
    /// Its 3D submix while its latest member is positioned ([`route_bus`]).
    bus: Option<audio::MixInId>,
}

impl TrackStream {
    /// Frames queued ahead of the play cursor.
    fn ahead(&self, stream: &audio::Stream) -> u64 {
        let total: u64 = self.queued.iter().map(|(_, n)| n).sum();
        let played = match (stream.packet_playhead(), self.queued.front()) {
            (Some((id, elapsed)), Some((front, _))) if id == *front => elapsed,
            _ => 0,
        };
        total.saturating_sub(played)
    }
}

pub struct MixerHost<C: Clips> {
    mixer: Arc<Mutex<audio::Mixer>>,
    clips: C,
    /// By the table's raw handle.
    voices: BTreeMap<u32, Voice>,
    tracks: BTreeMap<u32, TrackStream>,
    next_track: u32,
    counters: FeedCounters,
}

fn lock(m: &Mutex<audio::Mixer>) -> MutexGuard<'_, audio::Mixer> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl<C: Clips> MixerHost<C> {
    pub fn new(mixer: Arc<Mutex<audio::Mixer>>, clips: C) -> Self {
        MixerHost { mixer, clips, voices: BTreeMap::new(), tracks: BTreeMap::new(), next_track: 0, counters: FeedCounters::default() }
    }

    pub fn feed_counters(&self) -> FeedCounters {
        self.counters
    }

    /// Voices held: playing, fading, waiting or playing out.
    pub fn held(&self) -> usize {
        self.voices.len()
    }

    /// The voice of a table handle, as the mixer plays it.
    pub fn voice(&self, handle: Handle) -> Option<VoiceView> {
        let v = self.voices.get(&handle.raw())?;
        let mixer = lock(&self.mixer);
        let params = match v.plays {
            Plays::Buffer(id) => mixer.buffer(id).map(|b| b.params().clone()),
            Plays::Track(t) => self.tracks.get(&t).and_then(|t| mixer.stream(t.stream)).map(|s| s.params().clone()),
            Plays::Waiting { .. } => None,
        };
        // A positioned voice's place is its 3D submix's.
        let bus = match v.plays {
            Plays::Track(t) => self.tracks.get(&t).and_then(|t| t.bus),
            _ => v.bus,
        };
        Some(VoiceView {
            frequency: params.as_ref().map_or(0, |p| p.frequency),
            volume_mb: params.as_ref().map_or(audio::dsound::VOLUME_MIN_MB, |p| p.volume_mb),
            position: bus
                .and_then(|b| mixer.mix_in(b))
                .and_then(|m| m.params().spatial.as_ref())
                .map(|s| [s.position.x, s.position.y, s.position.z]),
            streamed: matches!(v.plays, Plays::Track(_)),
            waiting: matches!(v.plays, Plays::Waiting { .. }),
            cursor: match v.plays {
                Plays::Buffer(id) => mixer.buffer(id).map_or(0.0, |b| b.position_frames()),
                _ => 0.0,
            },
        })
    }

    fn live(&self) -> usize {
        self.voices.values().filter(|v| !v.ended).count()
    }

    fn refuse(&mut self, e: &ClipError) {
        match e {
            ClipError::Refused(_) => self.counters.clip_refused += 1,
            ClipError::Failed(_) => self.counters.clip_failed += 1,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        handle: u32,
        info: (u32, Option<(u32, u8)>),
        key: ClipKey,
        pitch: f32,
        distance: [f32; 2],
        submix_distance: bool,
        source: SourceParams,
        track: bool,
        follows: Option<u32>,
        tick: u32,
    ) {
        if self.live() >= MAX_VOICES {
            self.counters.culled += 1;
            return;
        }
        let selection = (key.range as u8 as i8, key.permutation as u8 as i8);
        let voice = |plays| Voice { plays, tag: info.0, selection, track: info.1, base_db: None, flat: None, pitch, distance, submix_distance, source, fade: None, ended: false, bus: None };
        if track {
            let chunks = match self.clips.stream(key) {
                Ok(c) => c,
                Err(e) => return self.refuse(&e),
            };
            let Some((t, cut)) = self.track_for(follows, &*chunks) else { return };
            if let Some(stream) = self.tracks.get_mut(&t) {
                stream.members.push(handle);
                stream.draining = false;
                stream.readers.push_back(Pending { chunks, cut });
            }
            self.voices.insert(handle, voice(Plays::Track(t)));
            self.counters.started += 1;
            self.pump(t);
            return;
        }
        match self.clips.get(key) {
            Ok(Got::Ready(clip)) => {
                if let Some(id) = self.buffer(&clip, 0) {
                    self.voices.insert(handle, voice(Plays::Buffer(id)));
                    self.counters.started += 1;
                }
            }
            Ok(Got::Pending) => {
                self.voices.insert(handle, voice(Plays::Waiting { key, tick }));
                self.counters.started += 1;
            }
            Err(e) => self.refuse(&e),
        }
    }

    /// The stream a track segment plays on and the frames to cut from its
    /// start: its predecessor's stream when it follows one of the same
    /// format, cut by the lead past [`SEAM_LEAD_MS`]; else a new one.
    fn track_for(&mut self, follows: Option<u32>, chunks: &dyn Chunks) -> Option<(u32, u64)> {
        let (channels, rate) = (chunks.channels(), chunks.rate());
        let before = follows.and_then(|f| match self.voices.get(&f)?.plays {
            Plays::Track(t) => Some(t),
            _ => None,
        });
        if let Some(t) = before {
            // Played-out packets leave the count first.
            self.pump(t);
            let mixer = lock(&self.mixer);
            if let Some(stream) = self.tracks.get_mut(&t).filter(|s| (s.channels, s.rate) == (channels, rate)) {
                let ahead = mixer.stream(stream.stream).map_or(0, |s| stream.ahead(s));
                let lead = u64::from(SEAM_LEAD_MS) * u64::from(rate) / 1000;
                if stream.readers.is_empty() && ahead > lead {
                    self.counters.seam_cuts += 1;
                    return Some((t, ahead - lead));
                }
                return Some((t, 0));
            }
        }
        let format = audio::WaveFormat::pcm16(channels, rate).ok()?;
        let mut stream = audio::Stream::new(format).ok()?;
        stream.set_volume(audio::dsound::VOLUME_MIN_MB);
        let id = lock(&self.mixer).add_stream(stream);
        let t = self.next_track;
        self.next_track = self.next_track.wrapping_add(1);
        self.tracks.insert(t, TrackStream { stream: id, channels, rate, queued: VecDeque::new(), readers: VecDeque::new(), members: Vec::new(), draining: false, bus: None });
        Some((t, 0))
    }

    /// A buffer of `clip`, playing from `offset` frames.
    fn buffer(&mut self, clip: &sound_clips::Clip, offset: usize) -> Option<audio::BufferId> {
        let format = audio::WaveFormat::pcm16(clip.channels, clip.rate).ok()?;
        let bytes: Vec<u8> = clip.pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut buffer = audio::SoundBuffer::from_data(format, bytes).ok()?;
        buffer.set_current_position(offset * usize::from(clip.channels.max(1)) * 2);
        buffer.set_volume(audio::dsound::VOLUME_MIN_MB);
        buffer.play(false);
        Some(lock(&self.mixer).add_buffer(buffer))
    }

    /// Feed track `t`'s stream up to [`STREAM_AHEAD_MS`] ahead.
    fn pump(&mut self, t: u32) {
        let Some(track) = self.tracks.get_mut(&t) else { return };
        let mut mixer = lock(&self.mixer);
        let Some(stream) = mixer.stream_mut(track.stream) else { return };
        let done: Vec<PacketId> = stream.take_completed().into_iter().map(|(id, _)| id).collect();
        track.queued.retain(|(id, _)| !done.contains(id));
        let ahead = u64::from(STREAM_AHEAD_MS) * u64::from(track.rate) / 1000;
        let channels = u64::from(track.channels.max(1));
        while track.ahead(stream) < ahead {
            let Some(front) = track.readers.front_mut() else { break };
            match front.chunks.next_chunk() {
                Ok(Some(pcm)) => {
                    let frames = pcm.len() as u64 / channels;
                    let skip = front.cut.min(frames);
                    front.cut -= skip;
                    let pcm = &pcm[(skip * channels) as usize..];
                    if pcm.is_empty() {
                        continue;
                    }
                    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
                    if let Ok(id) = stream.submit(&bytes) {
                        track.queued.push_back((id, frames - skip));
                        self.counters.streamed_chunks += 1;
                    }
                }
                Ok(None) => {
                    track.readers.pop_front();
                }
                Err(e) => {
                    track.readers.pop_front();
                    match e {
                        ClipError::Refused(_) => self.counters.clip_refused += 1,
                        ClipError::Failed(_) => self.counters.clip_failed += 1,
                    }
                }
            }
        }
    }

    /// Drop a voice; a track's stream goes with its last member, or drains
    /// first when that member played out — the packets already queued, not
    /// the reader's tail.
    fn end(&mut self, handle: u32, reason: Reason) {
        let Some(plays) = self.voices.get(&handle).map(|v| v.plays) else { return };
        match plays {
            Plays::Buffer(_) if reason == Reason::PlayedOut => {
                if let Some(v) = self.voices.get_mut(&handle) {
                    v.ended = true;
                }
            }
            Plays::Buffer(id) => {
                let bus = self.voices.remove(&handle).and_then(|v| v.bus);
                let mut mixer = lock(&self.mixer);
                mixer.remove_buffer(id);
                if let Some(bus) = bus {
                    mixer.remove_mix_in(bus);
                }
            }
            Plays::Waiting { .. } => {
                self.voices.remove(&handle);
            }
            Plays::Track(t) => {
                self.voices.remove(&handle);
                let Some(track) = self.tracks.get_mut(&t) else { return };
                track.members.retain(|&m| m != handle);
                if !track.members.is_empty() {
                    return;
                }
                if reason == Reason::PlayedOut {
                    // Retail's finish releases the channel (`0x127320`'s
                    // `0x12a5d0`): the packets already submitted play out
                    // and nothing more is read. The unread tail of the
                    // segment goes with the sound, so a track orphaned over
                    // a map load cannot play its file out beside the next
                    // map's sounds.
                    track.draining = true;
                    track.readers.clear();
                } else if let Some(track) = self.tracks.remove(&t) {
                    let mut mixer = lock(&self.mixer);
                    mixer.remove_stream(track.stream);
                    if let Some(bus) = track.bus {
                        mixer.remove_mix_in(bus);
                    }
                }
            }
        }
    }

    /// Volume, frequency and place of every voice for `scene`.
    fn place(&mut self, scene: &Scene) {
        let sources: BTreeMap<u32, SourceParams> = scene.sources.iter().map(|(h, s)| (h.raw(), *s)).collect();
        let gains: BTreeMap<_, _> = scene.gains.iter().map(|(h, db)| (h.raw(), *db)).collect();
        let mut mixer = lock(&self.mixer);
        let axes = listener_axes(mixer.listener());
        for (handle, v) in self.voices.iter_mut() {
            if let Some(s) = sources.get(handle) {
                v.source = *s;
            }
            if let Some(mix) = gains.get(handle) {
                v.base_db = mix.map(|mix| mix.db);
                v.flat = mix.map(|mix| mix.flat);
                if let Some(mix) = mix {
                    v.distance = mix.distance;
                }
            }
            let fade = match v.fade {
                Some((since, ticks)) => {
                    let gone = scene.tick.saturating_sub(since) as f32 / ticks.max(1) as f32;
                    let left = (1.0 - gone).clamp(0.0, 1.0);
                    if left > 0.0 { 20.0 * left.log10() } else { f32::NEG_INFINITY }
                }
                None => 0.0,
            };
            let heard = heard(&v.source, scene.ear.as_ref());
            let at = match heard {
                Heard::At(p) => Some(p),
                Heard::Flat | Heard::Silent => None,
            };
            let invert_distance = v.source.0[0] & (1 << 9) != 0;
            let distance = at.map_or(0.0, |p| distance_db(p, v.distance, invert_distance));
            let (channel_db, submix_mb) = if v.submix_distance {
                (0.0, millibels(distance))
            } else {
                (distance, 0)
            };
            let mb = match v.base_db {
                Some(db) if heard != Heard::Silent && fade.is_finite() => millibels(db + fade + channel_db),
                _ => audio::dsound::VOLUME_MIN_MB,
            };
            let spatial = at.map(|p| {
                // Right, up and front, in the mixer listener's own axes.
                let to = [0, 1, 2].map(|i| axes[0][i] * p[0] + axes[1][i] * p[1] + axes[2][i] * p[2]);
                Source3d {
                    position: Vec3::new(to[0], to[1], to[2]),
                    min_distance: f32::MAX,
                    max_distance: f32::MAX,
                    rolloff_factor: 0.0,
                    mode: Mode3d::HeadRelative,
                    ..Source3d::default()
                }
            });
            match v.plays {
                Plays::Buffer(id) => {
                    let Some(b) = mixer.buffer_mut(id) else { continue };
                    let (rate, channels) = (b.format().sample_rate(), b.format().channels());
                    b.set_frequency(frequency(rate, v.pitch));
                    b.set_volume(mb);
                    let bins = route_bus(&mut mixer, &mut v.bus, spatial, channels, submix_mb)
                        .or_else(|| v.flat.map(|mix| flat_bins(mix, channels)));
                    if let Some(b) = mixer.buffer_mut(id) {
                        b.set_source_3d(None);
                        b.set_mix_bins(bins);
                    }
                }
                Plays::Track(t) => {
                    let Some(track) = self.tracks.get_mut(&t) else { continue };
                    // The latest member sets the stream.
                    if track.members.last() != Some(handle) {
                        continue;
                    }
                    let (stream, rate, channels) = (track.stream, track.rate, track.channels);
                    let bins = route_bus(&mut mixer, &mut track.bus, spatial, channels, submix_mb)
                        .or_else(|| v.flat.map(|mix| flat_bins(mix, channels)));
                    if let Some(s) = mixer.stream_mut(stream) {
                        s.set_frequency(frequency(rate, v.pitch));
                        s.set_volume(mb);
                        s.set_source_3d(None);
                        s.set_mix_bins(bins);
                    }
                }
                Plays::Waiting { .. } => {}
            }
        }
    }

    /// Start the clips that finished decoding, at the elapsed offset; drop
    /// the ones later than [`LATE_LIMIT_MS`].
    fn late(&mut self, tick: u32) {
        let waiting: Vec<(u32, ClipKey, u32)> = self
            .voices
            .iter()
            .filter_map(|(h, v)| match v.plays {
                Plays::Waiting { key, tick } => Some((*h, key, tick)),
                _ => None,
            })
            .collect();
        for (handle, key, since) in waiting {
            let elapsed_ms = tick.saturating_sub(since) * 1000 / TICKS_PER_SECOND;
            match self.clips.get(key) {
                Ok(Got::Ready(clip)) => {
                    let offset = elapsed_ms as usize * clip.rate as usize / 1000;
                    if offset >= clip.pcm.len() / usize::from(clip.channels.max(1)) {
                        // It has played out while it decoded.
                        self.counters.clip_pending_dropped += 1;
                        self.voices.remove(&handle);
                        continue;
                    }
                    match self.buffer(&clip, offset) {
                        Some(id) => {
                            if let Some(v) = self.voices.get_mut(&handle) {
                                v.plays = Plays::Buffer(id);
                            }
                        }
                        None => {
                            self.voices.remove(&handle);
                        }
                    }
                }
                // A long line (dialogue, a cinematic's music) can take longer
                // to decode whole than a short sound lasts. Past the limit it
                // plays from its stream, cut to where it should be, rather
                // than being dropped.
                Ok(Got::Pending) if elapsed_ms > LATE_LIMIT_MS => {
                    let Ok(chunks) = self.clips.stream(key) else { continue };
                    let Some((t, _)) = self.track_for(None, &*chunks) else { continue };
                    let cut = u64::from(elapsed_ms) * u64::from(chunks.rate()) / 1000;
                    if let Some(stream) = self.tracks.get_mut(&t) {
                        stream.members.push(handle);
                        stream.draining = false;
                        stream.readers.push_back(Pending { chunks, cut });
                    }
                    if let Some(v) = self.voices.get_mut(&handle) {
                        v.plays = Plays::Track(t);
                    }
                    self.pump(t);
                }
                Ok(Got::Pending) => {}
                Err(e) => {
                    self.refuse(&e);
                    self.voices.remove(&handle);
                }
            }
        }
    }

    /// Free played-out buffers and drained streams.
    fn sweep(&mut self) {
        let mut mixer = lock(&self.mixer);
        self.voices.retain(|_, v| match v.plays {
            Plays::Buffer(id) if v.ended => {
                let playing = mixer.buffer(id).is_some_and(|b| b.is_playing());
                if !playing {
                    mixer.remove_buffer(id);
                    if let Some(bus) = v.bus {
                        mixer.remove_mix_in(bus);
                    }
                }
                playing
            }
            _ => true,
        });
        self.tracks.retain(|_, t| {
            let drained = t.draining && t.readers.is_empty() && mixer.stream(t.stream).is_none_or(|s| s.pending() == 0);
            if drained {
                mixer.remove_stream(t.stream);
                if let Some(bus) = t.bus {
                    mixer.remove_mix_in(bus);
                }
            }
            !drained
        });
    }
}

impl<C: Clips> TableHost for MixerHost<C> {
    fn event(&mut self, event: &TableEvent) {
        match *event {
            TableEvent::Started { handle, tag, selection, pitch, source, distance, submix_distance, track, follows, tick, .. } => {
                let key = clip_key(tag, selection.range, selection.permutation);
                let info = (tag.0, track.map(|(l, i)| (l.raw(), i)));
                self.start(handle.raw(), info, key, pitch, distance, submix_distance, source, track.is_some(), follows.map(|f| f.raw()), tick);
            }
            TableEvent::Stopped { handle, fade_ticks, tick } => {
                if let Some(v) = self.voices.get_mut(&handle.raw()) {
                    v.fade = Some((tick, fade_ticks));
                }
            }
            TableEvent::Ended { handle, reason, .. } => self.end(handle.raw(), reason),
        }
    }

    fn frame(&mut self, scene: &Scene) {
        self.late(scene.tick);
        self.place(scene);
        let tracks: Vec<u32> = self.tracks.keys().copied().collect();
        for t in tracks {
            self.pump(t);
        }
        self.sweep();
    }

    fn clear(&mut self) {
        let mut mixer = lock(&self.mixer);
        for v in self.voices.values() {
            if let Plays::Buffer(id) = v.plays {
                mixer.remove_buffer(id);
            }
            if let Some(bus) = v.bus {
                mixer.remove_mix_in(bus);
            }
        }
        for t in self.tracks.values() {
            mixer.remove_stream(t.stream);
            if let Some(bus) = t.bus {
                mixer.remove_mix_in(bus);
            }
        }
        drop(mixer);
        self.voices.clear();
        self.tracks.clear();
    }

    fn voices(&self) -> Vec<FeedVoice> {
        self.voices
            .iter()
            .map(|(&handle, v)| {
                let (voice, kind) = match v.plays {
                    Plays::Buffer(id) => (Some(id.raw()), FeedKind::Buffer),
                    Plays::Track(t) => (self.tracks.get(&t).map(|t| t.stream.raw()), FeedKind::Stream),
                    Plays::Waiting { .. } => (None, FeedKind::Waiting),
                };
                let bus = match v.plays {
                    Plays::Track(t) => self.tracks.get(&t).and_then(|t| t.bus),
                    _ => v.bus,
                };
                FeedVoice {
                    voice,
                    bus: bus.map(|b| b.raw()),
                    kind,
                    handle,
                    tag: v.tag,
                    range: v.selection.0,
                    permutation: v.selection.1,
                    looping: v.track,
                }
            })
            .collect()
    }

    fn counters(&self) -> Vec<(&'static str, u64)> {
        let c = self.counters;
        vec![
            ("feed.started", c.started),
            ("feed.culled", c.culled),
            ("feed.clip_pending_dropped", c.clip_pending_dropped),
            ("feed.clip_refused", c.clip_refused),
            ("feed.clip_failed", c.clip_failed),
            ("feed.streamed_chunks", c.streamed_chunks),
            ("feed.seam_cuts", c.seam_cuts),
        ]
    }
}

#[cfg(test)]
mod tests;
