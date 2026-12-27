//! Hearing a sound of the Sound screen: the audition's output plays its
//! mixer as it is edited, over again for a part that repeats, a moment at a
//! time as the playhead is dragged, and as quiet as the game has it at a
//! distance.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};

use map::{FourCC, TagId};
use sound_edit::Mixer;

use super::super::audition::{SoundInfo, sound_named};
use super::super::audition::stream::Source;
use super::super::App;
use super::super::tag_doc::TagDoc;
use super::Mix;

/// What a dragged playhead plays of the sound under it, ms.
const MOMENT_MS: u64 = 90;
/// The flags of a sound that takes its class's nearest and furthest
/// distance (`tags::sound::Playback::distance`).
const CLASS_NEAR: u16 = 0x400;
const CLASS_FAR: u16 = 0x800;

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
    /// Something else plays the mixer.
    over: AtomicBool,
}

/// The sound that plays.
pub(super) struct Playing {
    mix: u64,
    turn: u64,
    /// Where the playhead goes back to.
    began: u64,
    wants: Arc<Wants>,
}

/// A mixer as the audition's output takes one.
struct Player {
    mixer: Arc<Mutex<Mixer>>,
    wants: Arc<Wants>,
    rate: u32,
    gain: f32,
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
        self.rate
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
            None => self.wants.until.load(Relaxed).min(mixer.frames()),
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
            *frame = frame.map(|s| s.clamp(-1.0, 1.0) * self.gain);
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

/// The game's sound a document goes into, as the open level has it.
#[derive(Clone)]
pub struct Own {
    pub tag: TagId,
    pub info: SoundInfo,
}

/// The nearest and furthest distance of sound class `class` of the level's
/// sound classes (`sncl`, a row of `0x5c` bytes a class).
fn class_reach(doc: &TagDoc, class: u8) -> Option<[f64; 2]> {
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

impl App {
    /// The game's sound that sound `id` goes into, when the open level has
    /// it.
    pub fn mix_own(&mut self, id: u64) -> Option<Own> {
        let path = self.mixes.get(id).ok()?.project().target.as_ref()?.tag.clone();
        // Asked every frame: read once for a sound of a map, there or not.
        let key = format!("{}|{path}", self.shown_map_name().unwrap_or_default());
        if let Some((k, own)) = &self.mixes.get(id).ok()?.own
            && *k == key
        {
            return own.clone();
        }
        let tag = sound_named(self.shown_tags(), &path);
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

    /// Where sound `id` has got to: its playhead, moving while it plays.
    pub fn mix_head(&self, id: u64) -> u64 {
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
        self.mix_start(id, at, until, at)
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

    /// Plays from `at` up to `until`. The playhead goes back to `began`.
    fn mix_start(&mut self, id: u64, at: u64, until: Option<u64>, began: u64) -> Result<(), String> {
        let gain = self.mix_loudness(id);
        let mix = self.mixes.get(id)?;
        let Some(mixer) = mix.mixer.clone() else {
            return Err("its sounds are still being read".into());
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
            over: AtomicBool::new(false),
        });
        // A moment of a dragged playhead does not repeat.
        if until.is_none() || !mix.repeat {
            mix.wants(&wants, gain);
        } else {
            wants.gain.store((gain as f32).to_bits(), Relaxed);
        }
        let player = Player { mixer, wants: wants.clone(), rate: mix.rate(), gain: gain as f32 };
        let turn = self.sound_stream(Box::new(player)).map_err(|e| e.to_string())?;
        self.mixes.playing = Some(Playing { mix: id, turn, began, wants });
        if let Ok(mix) = self.mixes.get_mut(id) {
            mix.head = began;
        }
        Ok(())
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
        let playing = self.mix_playing() == Some(id);
        let mix = self.mixes.get_mut(id)?;
        let at = at.min(mix.end());
        let moment = u64::from(mix.rate()) * MOMENT_MS / 1000;
        mix.head = at;
        let on = self.mixes.playing.as_mut().filter(|p| {
            // A moment gives way to the next one.
            playing && p.wants.until.load(Relaxed).saturating_sub(p.began) > moment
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
        let gain = self.mix_loudness(id);
        if let (Some(p), Ok(mix)) = (&self.mixes.playing, self.mixes.get(id)) {
            mix.wants(&p.wants, gain);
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
