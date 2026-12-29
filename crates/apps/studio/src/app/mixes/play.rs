//! Hearing a sound of the Sound screen: the audition's output plays its
//! mixer as it is edited, over again for a part that repeats, a moment at a
//! time as the playhead is dragged, and as quiet as the game has it at a
//! distance.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};

use map::{FourCC, TagId};
use sound_edit::mixdown::LoopParts;
use sound_edit::{Mixer, Wave};

use super::super::audition::{SoundInfo, sound_named};
use super::super::audition::stream::Source;
use super::super::App;
use super::super::tag_doc::TagDoc;
use super::Mix;

/// What is heard of a loop on each side of where its end meets its start, s.
const ROUND_S: f64 = 1.5;
/// How long it takes to come in and to go before the next time round, s.
const SOFT_S: f64 = 0.03;
/// What a dragged playhead plays of the sound under it, ms.
const MOMENT_MS: u64 = 90;
/// The flags of a sound that takes its class's nearest and furthest
/// distance (`tags::sound::Playback::distance`).
pub(super) const CLASS_NEAR: u16 = 0x400;
pub(super) const CLASS_FAR: u16 = 0x800;

/// The distances `info`'s sound has of its own, and not of its class.
pub(super) fn own_reach(info: &super::super::audition::SoundInfo) -> Option<[f64; 2]> {
    let of_class = info.flags & (CLASS_NEAR | CLASS_FAR) != 0;
    info.playback.as_ref().filter(|_| !of_class).map(|p| p.distance.map(f64::from))
}

/// How loud the game plays a sound of these distances `away` from it, both
/// in world units, as a factor: `0x12ac20`, whose port is
/// `sim_bridge`'s `distance_gain`.
pub fn heard_at([near, far]: [f64; 2], away: f64) -> f64 {
    let inner = near.max(0.001);
    let ramp = if far > inner { ((far - away) / (far - inner)).clamp(0.0, 1.0) } else { f64::from(away <= inner) };
    inner / inner.max(away) * ramp
}

/// What the audio thread goes by, changed as it plays.
struct Wants {
    /// The part that repeats; none when `to` is 0.
    from: AtomicU64,
    to: AtomicU64,
    /// Where it stops.
    until: AtomicU64,
    /// An `f32`'s bits.
    gain: AtomicU32,
    /// Semitones and dB, as f32 bits, chosen within the game's ranges.
    variation: [AtomicU32; 2],
    /// Something else plays the mixer.
    over: AtomicBool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlayMode {
    Editor,
    Game { sample: [u32; 2] },
    Comparison,
    BestParts,
    Recording { without: Option<u64> },
}

impl PlayMode {
    fn follows_edits(self) -> bool {
        matches!(self, Self::Editor | Self::Game { .. })
    }
}

/// The sound that plays.
pub(super) struct Playing {
    mix: u64,
    pub(super) turn: u64,
    /// Where the playhead goes back to.
    began: u64,
    wants: Arc<Wants>,
    /// The loop's join is what plays, cut out of these.
    round: Option<Arc<Mutex<Arc<LoopParts>>>>,
    parts: Option<Arc<Mutex<Mixer>>>,
    mode: PlayMode,
}

/// A mixer as the audition's output takes one.
struct Player {
    mixer: Arc<Mutex<Mixer>>,
    wants: Arc<Wants>,
    rate: u32,
    gain: f32,
    mode: PlayMode,
}

impl Player {
    /// The part that repeats, if one does.
    fn part(&self) -> Option<(u64, u64)> {
        let (from, to) = (self.wants.from.load(Relaxed), self.wants.to.load(Relaxed));
        (from < to).then_some((from, to))
    }
}

impl Source for Player {
    fn rate(&self) -> u32 {
        let pitch = f32::from_bits(self.wants.variation[0].load(Relaxed));
        (f64::from(self.rate) * (f64::from(pitch) / 12.0).exp2()).round() as u32
    }

    fn pull(&mut self, out: &mut [f32]) -> usize {
        if self.wants.over.load(Relaxed) {
            return 0;
        }
        let part = self.part();
        let mut mixer = self.mixer.lock().unwrap_or_else(PoisonError::into_inner);
        let end = match part {
            Some((from, to)) => {
                if mixer.position() >= to && mixer.seek(from).is_err() {
                    return 0;
                }
                to
            }
            None => {
                let until = self.wants.until.load(Relaxed);
                match self.mode {
                    PlayMode::Editor | PlayMode::Game { .. } => until.min(mixer.frames()),
                    // The click of stopping playback must not lose the
                    // recording clock at the last of the backing audio.
                    PlayMode::Recording { .. } | PlayMode::Comparison | PlayMode::BestParts => until,
                }
            }
        };
        let left = usize::try_from(end.saturating_sub(mixer.position())).unwrap_or(usize::MAX);
        let frames = left.min(out.len() / 2);
        let out = &mut out[..frames * 2];
        mixer.render(out);
        drop(mixer);
        // To the new loudness over the block, so a dragged distance does not
        // crackle. What is too loud for the file is cut to fit here as there.
        let to = f32::from_bits(self.wants.gain.load(Relaxed));
        let step = (to - self.gain) / frames.max(1) as f32;
        for frame in out.as_chunks_mut::<2>().0 {
            self.gain += step;
            *frame = if matches!(self.mode, PlayMode::Comparison | PlayMode::BestParts | PlayMode::Game { .. }) {
                frame.map(|s| (s * self.gain).clamp(-1.0, 1.0))
            } else {
                frame.map(|s| s.clamp(-1.0, 1.0) * self.gain)
            };
        }
        self.gain = to;
        frames
    }

    fn at(&self) -> u64 {
        let at = self.mixer.lock().unwrap_or_else(PoisonError::into_inner).position();
        match self.part() {
            Some((from, to)) if at >= to => from,
            _ => at,
        }
    }
}

/// The end of a loop and then its start, over and over, as the audition's
/// output takes them.
struct Join {
    parts: Arc<Mutex<Arc<LoopParts>>>,
    wants: Arc<Wants>,
    rate: u32,
    /// How far through a time round it is, frames.
    at: usize,
    /// Frames of the document in one of the loop.
    times: f64,
}

/// How much of a loop of `frames` is heard on each side of its join, and
/// whether that is not all of it.
fn sides(frames: usize, rate: u32) -> (usize, bool) {
    let side = (f64::from(rate) * ROUND_S) as usize;
    if frames <= 2 * side { (frames / 2, false) } else { (side, true) }
}

/// Frame `at` of a time round: which of the loop's `body` it is, and how loud.
/// What is heard is the body's last `side` frames and then its first. Only
/// where that jumps from one time round to the next, which the game does not,
/// it is faded.
fn placed(body: usize, side: usize, part: bool, soft: usize, at: usize) -> (usize, f32) {
    let place = if at < side { body - side + at } else { at - side };
    let edge = at.min((2 * side).saturating_sub(at + 1));
    let gain = if part && edge < soft { edge as f32 / soft as f32 } else { 1.0 };
    (place, gain)
}

impl Join {
    fn body(&self) -> Arc<LoopParts> {
        self.parts.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// One frame of `wave`, left and right.
    fn frame(wave: &Wave, at: usize) -> [f32; 2] {
        let ch = usize::from(wave.channels.max(1));
        [0, ch.min(2) - 1].map(|side| wave.pcm.get(at * ch + side).map_or(0.0, |&s| f32::from(s) / 32768.0))
    }
}

impl Source for Join {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn pull(&mut self, out: &mut [f32]) -> usize {
        if self.wants.over.load(Relaxed) {
            return 0;
        }
        let parts = self.body();
        let frames = parts.body.frames();
        let (side, part) = sides(frames, self.rate);
        if side == 0 {
            return 0;
        }
        if self.at >= 2 * side {
            self.at = 0;
        }
        // Up to the next jump and not over it.
        let until = if self.at < side { side } else { 2 * side };
        let count = (until - self.at).min(out.len() / 2);
        let soft = (f64::from(self.rate) * SOFT_S) as usize;
        let loud = f32::from_bits(self.wants.gain.load(Relaxed));
        for frame in out.as_chunks_mut::<2>().0.iter_mut().take(count) {
            let (place, gain) = placed(frames, side, part, soft, self.at);
            *frame = Join::frame(&parts.body, place).map(|s| s * gain * loud);
            self.at += 1;
        }
        count
    }

    fn at(&self) -> u64 {
        let frames = self.body().body.frames();
        let (side, part) = sides(frames, self.rate);
        let at = if self.at >= 2 * side { 0 } else { self.at };
        let place = if side == 0 { 0 } else { placed(frames, side, part, 0, at).0 };
        self.wants.from.load(Relaxed) + (place as f64 * self.times) as u64
    }
}

/// The game's sound a document goes into, as the open level has it.
#[derive(Clone)]
pub struct Own {
    pub tag: TagId,
    pub info: SoundInfo,
}

/// The nearest and furthest distance of sound class `class` of the level's
/// sound classes (`sncl`, a row of `0x5c` bytes a class).
pub(super) fn class_reach(doc: &TagDoc, class: u8) -> Option<[f64; 2]> {
    let tag = doc.tags().iter().find(|t| t.group == FourCC(*b"sncl"))?;
    let word = |at: u32| doc.read(tag.id, at, 4).and_then(|b| <[u8; 4]>::try_from(&b[..]).ok()).map(u32::from_le_bytes);
    if u32::from(class) >= word(tag.address)? {
        return None;
    }
    let row = word(tag.address + 4)? + u32::from(class) * 0x5c;
    let distance = |at: u32| word(row + at).map(|v| f64::from(f32::from_bits(v)));
    Some([distance(0x18)?, distance(0x1c)?])
}

impl Mix {
    fn wants(&self, wants: &Wants, gain: f64) {
        let (from, to) = if self.repeat { self.repeats() } else { (0, 0) };
        wants.from.store(from, Relaxed);
        wants.to.store(to, Relaxed);
        wants.gain.store((gain as f32).to_bits(), Relaxed);
    }
}

#[cfg_attr(test, heard_macro::heard(looks(mix_own, mix_reach)))]
impl App {
    /// The game's sound that sound `id` goes into, when the open level has
    /// it.
    pub fn mix_own(&mut self, id: u64) -> Option<Own> {
        let target = self.mixes.get(id).ok()?.project().target.clone()?;
        // Asked every frame: read once for a sound of a map, there or not.
        let key = format!("{}|{}|{:?}", self.shown_map_name().unwrap_or_default(), target.tag, target.looping);
        if let Some((k, own)) = &self.mixes.get(id).ok()?.own
            && *k == key
        {
            return own.clone();
        }
        // Of a looping one it is the sound that goes round.
        let tag = match target.looping {
            Some(_) => self.loop_round(&target).ok().and_then(|round| round.pieces[1]),
            None => sound_named(self.shown_tags(), &target.tag),
        };
        let info = tag.map(|tag| (tag, self.sound_info(tag)));
        if let Some((_, Err(why))) = &info
            && super::super::art_reads::is_reading(&why.to_string())
        {
            return None;
        }
        let own = info.and_then(|(tag, info)| Some(Own { tag, info: info.ok()? }));
        self.mixes.get_mut(id).ok()?.own = Some((key, own.clone()));
        own
    }

    /// Where sound `id` is loudest up to and where it is silent, world
    /// units: what it is set to, else what the game's sound or its class
    /// has. `None` with no level that says.
    pub fn mix_reach(&mut self, id: u64) -> Option<[f64; 2]> {
        let target = self.mixes.get(id).ok()?.project().target.clone()?;
        if let Some(set) = target.distance {
            return Some(set);
        }
        let own = self.mix_own(id);
        let named = target.class.as_deref().and_then(|c| ::workspace::import::class_of(c).ok());
        let class = named.or(own.as_ref().map(|o| o.info.class)).unwrap_or(::workspace::import::DEFAULT_CLASS);
        let of_class = class_reach(self.shown_tags(), class);
        let Some(own) = own.and_then(|o| Some((o.info.flags, o.info.playback?.distance.map(f64::from)))) else {
            return of_class;
        };
        let (flags, mut reach) = own;
        if let Some(class) = of_class {
            for (flag, i) in [(CLASS_NEAR, 0), (CLASS_FAR, 1)] {
                if flags & flag != 0 {
                    reach[i] = class[i];
                }
            }
        }
        Some(reach)
    }

    /// Where sound `id` has got to: its playhead, moving while it plays and
    /// while a take grows.
    pub fn mix_head(&self, id: u64) -> u64 {
        if let Some(at) = self.mix_taken_to(id) {
            return at;
        }
        let playing = self.mixes.playing.as_ref().filter(|p| p.mix == id);
        let heard = playing.and_then(|p| self.audition.heard(p.turn));
        heard.or_else(|| self.mixes.get(id).ok().map(|m| m.head)).unwrap_or(0)
    }

    /// The sound of the Sound screen that plays.
    pub fn mix_playing(&self) -> Option<u64> {
        let p = self.mixes.playing.as_ref()?;
        self.audition.heard(p.turn).map(|_| p.mix)
    }

    /// Plays sound `id`: the stretch when one is picked, else from the
    /// playhead to the end, and over again when it repeats.
    pub fn mix_play(&mut self, id: u64) -> Result<(), String> {
        self.mix_play_mode(id, PlayMode::Editor)
    }

    /// Play the current edit with a draw from the game's variation ranges.
    pub fn mix_game_audition(&mut self, id: u64) -> Result<(), String> {
        use std::hash::{BuildHasher, RandomState};
        let word = RandomState::new().hash_one(id);
        let sample = [word as u32, (word >> 32) as u32];
        self.mix_play_mode(id, PlayMode::Game { sample })
    }

    /// The actual playback draw. Moves stay on that draw as its bounds change.
    pub fn mix_game_variation(&self, id: u64) -> Option<[f32; 2]> {
        let playing = self.mixes.playing.as_ref()?;
        (playing.mix == id && matches!(playing.mode, PlayMode::Game { .. }) && self.mix_playing() == Some(id))
            .then(|| std::array::from_fn(|i| f32::from_bits(playing.wants.variation[i].load(Relaxed))))
    }

    fn game_variation(&mut self, id: u64, mode: PlayMode) -> [f32; 2] {
        let PlayMode::Game { sample } = mode else { return [0.0; 2] };
        let target = self.mixes.get(id).ok().and_then(|mix| mix.project().target.clone());
        let own = self.mix_own(id).and_then(|own| own.info.playback);
        let pitch = target.as_ref().and_then(|t| t.pitch_cents).or_else(|| own.as_ref().map(|p| p.pitch_cents));
        let volume = target.as_ref().and_then(|t| t.volume_db).or_else(|| own.as_ref().map(|p| {
            let low = f64::from(p.gain_db);
            [low, low + f64::from(p.gain_range_db)]
        }));
        let draw = |[lo, hi]: [f64; 2], word: u32| (lo + (hi - lo) * f64::from(word) / f64::from(u32::MAX)) as f32;
        [
            pitch.map_or(0.0, |p| draw(p.map(|c| f64::from(c) / 100.0), sample[0])),
            volume.map_or(0.0, |db| draw(db, sample[1])),
        ]
    }

    fn mix_play_mode(&mut self, id: u64, mode: PlayMode) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let end = mix.end();
        if end == 0 {
            return Err("there is no sound in it yet".into());
        }
        let (at, until) = match &mix.stretch {
            _ if mix.repeat => {
                let (from, to) = mix.repeats();
                (if (from..to).contains(&mix.head) { mix.head } else { from }, None)
            }
            Some(sel) => (sel.from, Some(sel.to)),
            None => (if mix.head < end { mix.head } else { 0 }, None),
        };
        if self.mix_recorder(id).is_some_and(|r| r.is_taking()) {
            return Err("finish the take before changing playback".into());
        }
        self.mix_start_with(id, at, until, at, mode)
    }

    /// Plays sound `id` from `from` (else the playhead) up to `to` (else its
    /// end), or as [`Self::mix_play`] does with neither.
    pub fn mix_play_part(&mut self, id: u64, from: Option<u64>, to: Option<u64>) -> Result<(), String> {
        if from.is_none() && to.is_none() {
            return self.mix_play(id);
        }
        let mix = self.mixes.get(id)?;
        let (from, end) = (from.unwrap_or(mix.head), mix.end());
        if from >= to.unwrap_or(end).min(end) {
            return Err(format!("there is no sound from {from} to {}: it ends at {end}", to.unwrap_or(end)));
        }
        self.mix_start(id, from, to, from)
    }

    /// Change the audition clock while keeping the playhead in the document.
    pub fn mix_speed(&mut self, id: u64, speed: super::PlaySpeed) -> Result<(), String> {
        let restart = self.mixes.playing.as_ref().is_some_and(|p| p.mix == id && p.mode == PlayMode::Editor && p.round.is_none())
            && self.mix_playing() == Some(id);
        let at = self.mix_head(id);
        let mix = self.mixes.get_mut(id)?;
        if mix.look.speed == speed {
            return Ok(());
        }
        mix.look.speed = speed;
        if restart {
            mix.head = at;
            self.mix_play(id)?;
        }
        Ok(())
    }

    /// Plays from `at` up to `until`. The playhead goes back to `began`.
    pub(super) fn mix_start(&mut self, id: u64, at: u64, until: Option<u64>, began: u64) -> Result<(), String> {
        if self.mix_recorder(id).is_some_and(|r| r.is_taking()) {
            return Err("finish the take before changing playback".into());
        }
        self.mix_start_with(id, at, until, began, PlayMode::Editor)
    }

    /// A fixed monitor stream, with its own clock and no repeating or seeking.
    pub(super) fn mix_record_play(&mut self, id: u64, at: u64, until: u64, without: Option<u64>) -> Result<(), String> {
        self.mix_start_with(id, at, Some(until), at, PlayMode::Recording { without })
    }

    fn mix_start_with(&mut self, id: u64, at: u64, until: Option<u64>, began: u64, mode: PlayMode) -> Result<(), String> {
        let variation = self.game_variation(id, mode);
        let gain = self.mix_loudness(id) * 10.0_f64.powf(f64::from(variation[1]) / 20.0);
        let mix = self.mixes.get(id)?;
        let Some(mixer) = mix.mixer.clone() else {
            return Err("its sounds are still being read".into());
        };
        let mixer = match mode {
            PlayMode::Editor | PlayMode::Game { .. } | PlayMode::Comparison | PlayMode::BestParts => mixer,
            PlayMode::Recording { without } => {
                let mut monitor = mixer.lock().unwrap_or_else(PoisonError::into_inner).clone();
                if let Some(track) = without {
                    let mut backing = mix.project().clone();
                    let excluded = backing.track_mut(track)?;
                    excluded.mute = true;
                    excluded.solo = false;
                    monitor.update(&backing, &mix.pool)?;
                }
                Arc::new(Mutex::new(monitor))
            }
        };
        if let Some(last) = &self.mixes.playing {
            last.wants.over.store(true, Relaxed);
        }
        mixer.lock().unwrap_or_else(PoisonError::into_inner).seek(at)?;
        let wants = Arc::new(Wants {
            from: AtomicU64::new(0),
            to: AtomicU64::new(0),
            until: AtomicU64::new(until.unwrap_or(u64::MAX)),
            gain: AtomicU32::new(0),
            variation: variation.map(|v| AtomicU32::new(v.to_bits())),
            over: AtomicBool::new(false),
        });
        // A moment of a dragged playhead does not repeat.
        if mode.follows_edits() && (until.is_none() || !mix.repeat) {
            mix.wants(&wants, gain);
        } else {
            wants.gain.store((gain as f32).to_bits(), Relaxed);
        }
        let rate = if mode == PlayMode::Editor {
            (f64::from(mix.rate()) * mix.look.speed.factor()).round() as u32
        } else {
            mix.rate()
        };
        let player = Player { mixer, wants: wants.clone(), rate, gain: gain as f32, mode };
        let turn = self.sound_stream(Box::new(player)).map_err(|e| e.to_string())?;
        self.mixes.playing = Some(Playing { mix: id, turn, began, wants, round: None, parts: None, mode });
        if let Ok(mix) = self.mixes.get_mut(id) {
            mix.head = began;
        }
        Ok(())
    }

    pub(super) fn mix_play_compared(
        &mut self,
        id: u64,
        mixer: Mixer,
        from: u64,
        to: u64,
        gain_db: f64,
    ) -> Result<(), String> {
        self.mix_play_snapshot(id, mixer, from, to, gain_db, PlayMode::Comparison)
    }

    pub fn mix_playing_parts(&self, id: u64) -> bool {
        self.mix_playing() == Some(id) && self.mixes.playing.as_ref().is_some_and(|p| p.mode == PlayMode::BestParts)
    }

    pub(super) fn mix_play_parts(&mut self, id: u64, mut mixer: Mixer, from: u64, to: u64) -> Result<(), String> {
        if self.mix_playing_parts(id)
            && let Some(playing) = self.mixes.playing.as_ref()
            && let Some(previous) = &playing.parts
        {
            let mut active = previous.lock().unwrap_or_else(PoisonError::into_inner);
            let next = active.position();
            mixer.seek(if (from..to).contains(&next) { next } else { from })?;
            playing.wants.until.store(to, Relaxed);
            *active = mixer;
            return Ok(());
        }
        self.mix_play_snapshot(id, mixer, from, to, 0.0, PlayMode::BestParts)
    }

    fn mix_play_snapshot(
        &mut self,
        id: u64,
        mut mixer: Mixer,
        from: u64,
        to: u64,
        gain_db: f64,
        mode: PlayMode,
    ) -> Result<(), String> {
        mixer.seek(from)?;
        let gain = 10.0_f64.powf(gain_db / 20.0) as f32;
        let rate = mixer.project().rate;
        let wants = Arc::new(Wants {
            from: AtomicU64::new(0),
            to: AtomicU64::new(0),
            until: AtomicU64::new(to),
            gain: AtomicU32::new(gain.to_bits()),
            variation: std::array::from_fn(|_| AtomicU32::new(0)),
            over: AtomicBool::new(false),
        });
        let mixer = Arc::new(Mutex::new(mixer));
        let parts = (mode == PlayMode::BestParts).then(|| mixer.clone());
        let player = Player { mixer, wants: wants.clone(), rate, gain, mode };
        let turn = self.sound_stream(Box::new(player)).map_err(|e| e.to_string())?;
        if let Some(last) = &self.mixes.playing {
            last.wants.over.store(true, Relaxed);
        }
        self.mixes.playing = Some(Playing { mix: id, turn, began: from, wants, round: None, parts, mode });
        Ok(())
    }

    /// Plays the end of sound `id`'s loop into its start, over and over, as
    /// it is saved. What is changed is heard as soon as it is worked out.
    pub fn mix_join(&mut self, id: u64) -> Result<(), String> {
        if self.mix_recorder(id).is_some_and(|r| r.is_taking()) {
            return Err("finish the take before listening to the loop join".into());
        }
        let gain = self.mix_loudness(id);
        let mix = self.mixes.get_mut(id)?;
        let points = mix.project().loop_points.ok_or("no part of it is marked to go round: Shift and a drag on the ruler marks it")?;
        let parts = mix.parts().ok_or("the loop is still being worked out")?;
        let (began, rate, times) = (mix.head, parts.body.rate, f64::from(mix.rate()) / f64::from(parts.body.rate));
        if let Some(last) = &self.mixes.playing {
            last.wants.over.store(true, Relaxed);
        }
        let wants = Arc::new(Wants {
            from: AtomicU64::new(points.from),
            to: AtomicU64::new(0),
            until: AtomicU64::new(u64::MAX),
            gain: AtomicU32::new((gain as f32).to_bits()),
            variation: std::array::from_fn(|_| AtomicU32::new(0)),
            over: AtomicBool::new(false),
        });
        let round = Arc::new(Mutex::new(parts));
        let join = Join { parts: round.clone(), wants: wants.clone(), rate, at: 0, times };
        let turn = self.sound_stream(Box::new(join)).map_err(|e| e.to_string())?;
        self.mixes.playing = Some(Playing { mix: id, turn, began, wants, round: Some(round), parts: None, mode: PlayMode::Editor });
        Ok(())
    }

    /// Whether what plays is sound `id`'s loop where it joins.
    pub fn mix_joining(&self, id: u64) -> bool {
        self.mix_playing() == Some(id) && self.mixes.playing.as_ref().is_some_and(|p| p.round.is_some())
    }

    /// How loud sound `id` is at the distance it is heard from.
    fn mix_loudness(&mut self, id: u64) -> f64 {
        let away = self.mixes.get(id).ok().and_then(|m| m.away);
        away.and_then(|away| self.mix_reach(id).map(|reach| heard_at(reach, away))).unwrap_or(1.0)
    }

    /// Stops it. The playhead goes back to where it began, or stays where
    /// the sound had got to. Whether one was playing.
    pub fn mix_stop(&mut self, stay: bool) -> bool {
        let Some(p) = self.mixes.playing.take() else { return false };
        p.wants.over.store(true, Relaxed);
        let Some(at) = self.audition.heard(p.turn) else { return false };
        self.sound_stop();
        if let Ok(mix) = self.mixes.get_mut(p.mix) {
            mix.head = if stay { at } else { p.began };
        }
        true
    }

    /// Puts the playhead of sound `id` at `at`. What plays goes on from
    /// there; when nothing does, `heard` plays a moment of it.
    pub fn mix_seek(&mut self, id: u64, at: u64, heard: bool) -> Result<(), String> {
        if self.mix_recorder(id).is_some_and(|r| r.is_taking()) {
            return Err("finish the take before moving the playhead".into());
        }
        if self.mix_joining(id) {
            // It is at its own place. Somewhere else is the end of it.
            self.mix_stop(false);
        }
        let playing = self.mix_playing() == Some(id);
        let mix = self.mixes.get_mut(id)?;
        let at = at.min(mix.end());
        let moment = u64::from(mix.rate()) * MOMENT_MS / 1000;
        mix.head = at;
        let on = self.mixes.playing.as_mut().filter(|p| {
            // A moment gives way to the next one.
            playing && p.mode == PlayMode::Editor && p.wants.until.load(Relaxed).saturating_sub(p.began) > moment
        });
        if let Some(p) = on {
            p.began = at;
            if p.wants.until.load(Relaxed) <= at {
                p.wants.until.store(u64::MAX, Relaxed);
            }
            if let Some(mut mixer) = self.mixes.get(id)?.mixer() {
                mixer.seek(at)?;
            }
            return Ok(());
        }
        if heard && self.mixes.get(id)?.mixer.is_some() {
            return self.mix_start(id, at, Some(at + moment), at);
        }
        Ok(())
    }

    /// What plays goes by how sound `id` is set now.
    pub fn mix_follow(&mut self, id: u64) {
        if self.mix_playing() != Some(id) {
            return;
        }
        let Some(mode) = self.mixes.playing.as_ref().map(|p| p.mode).filter(|m| m.follows_edits()) else { return };
        let variation = self.game_variation(id, mode);
        let gain = self.mix_loudness(id) * 10.0_f64.powf(f64::from(variation[1]) / 20.0);
        if let (Some(p), Ok(mix)) = (&self.mixes.playing, self.mixes.get(id)) {
            for (to, value) in p.wants.variation.iter().zip(variation) {
                to.store(value.to_bits(), Relaxed);
            }
            match (&p.round, mix.project().loop_points) {
                (Some(_), Some(points)) => {
                    p.wants.from.store(points.from, Relaxed);
                    p.wants.gain.store((gain as f32).to_bits(), Relaxed);
                }
                // Nothing goes round any more.
                (Some(_), None) => p.wants.over.store(true, Relaxed),
                (None, _) => mix.wants(&p.wants, gain),
            }
        }
    }

    /// Gives the join that plays the loop as it is cut now.
    pub(super) fn mix_follow_join(&mut self) {
        let Some((id, round)) = self.mixes.playing.as_ref().and_then(|p| Some((p.mix, p.round.clone()?))) else { return };
        if let Some(parts) = self.mixes.get_mut(id).ok().and_then(Mix::parts) {
            let mut held = round.lock().unwrap_or_else(PoisonError::into_inner);
            if !Arc::ptr_eq(&held, &parts) && held.body.rate == parts.body.rate {
                *held = parts;
            }
        }
    }

    /// Lets go of a sound that has come to its end.
    pub(super) fn mix_follow_head(&mut self) {
        if self.mixes.playing.as_ref().is_some_and(|p| self.audition.heard(p.turn).is_none())
            && let Some(p) = self.mixes.playing.take()
        {
            p.wants.over.store(true, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_join_is_the_end_and_then_the_start_and_soft_only_where_the_game_does_not_jump() {
        // Ten seconds: a second and a half on each side.
        let (side, part) = sides(441_000, 44_100);
        assert_eq!((side, part), (66_150, true));
        let at = |n| placed(441_000, side, part, 1_323, n);
        assert_eq!((at(0), at(side - 1), at(side)), ((441_000 - side, 0.0), (440_999, 1.0), (0, 1.0)));
        assert_eq!(at(2 * side - 1), (side - 1, 0.0));
        // One no longer than that is all of it, with nothing to hide.
        let (side, part) = sides(1_000, 44_100);
        assert_eq!((side, part), (500, false));
        assert!((0..1_000).all(|n| placed(1_000, side, part, 1_323, n) == ((n + 500) % 1_000, 1.0)));
    }
}
