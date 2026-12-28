//! Recording on the Sound screen. A press of Record in the window turns the
//! microphone on for the sound in front ([`App::mix_listen`]): its level
//! shows, and a take can begin. A take grows as it is heard and becomes a
//! clip when it ends ([`sound_edit::Take`]).
//!
//! Only a person can turn a microphone on. What does it wants a [`ByHand`],
//! which only a frame of the window can make, and the agent API has no
//! window. A call can begin and end takes while it is on (`mix.record`), and
//! is refused with [`OFF`] while it is not.
//!
//! It goes off with a press, when another tab comes to the front, and when
//! the sound is closed. The device is `audio::input`'s on the desktop. The
//! browser's page has none ([`ears::open`]).
use std::sync::Arc;

use sound_edit::overview::Overview;
use sound_edit::project::Track;
use sound_edit::take::Take;
use timeline::host_clock::Instant;

use super::super::App;
use super::super::shell::Doc;
use super::open::key_of;
use super::{Mix, ears};

/// Said of a take that is asked for while the microphone is off.
pub const OFF: &str = "the microphone is off. Only a person can turn it on, by pressing Record on the Sound screen in Studio's window: no call can";
/// The longest a take gets, s. It ends by itself there.
const LONGEST_S: usize = 600;
/// With nothing but exact silence for this long, something is wrong, s: a
/// microphone always hears a little.
const DEAF_S: f64 = 1.5;
/// How fast the level falls again, dB a second.
const FALLS: f32 = 24.0;
/// The most a device can be late and be put right, ms.
const LATEST_MS: f64 = 1000.0;

/// A press of a button or a key in Studio's window.
pub struct ByHand(());

impl ByHand {
    /// None without a window: in a render, a script or a server.
    #[cfg(feature = "native")]
    pub(crate) fn of(studio: &crate::ui::Studio) -> Option<Self> {
        studio.dialogs.then_some(ByHand(()))
    }

    /// The page is always a window.
    #[cfg(not(feature = "native"))]
    pub(crate) fn of(_studio: &crate::ui::Studio) -> Option<Self> {
        Some(ByHand(()))
    }
}

/// A device that is open.
pub(in crate::app) trait Ear {
    /// Its rate and its channels, or why it could not be opened. None until
    /// that is known.
    fn format(&self) -> Option<Result<(u32, usize), String>>;
    /// All it has heard since the last time, interleaved.
    fn heard(&mut self) -> Vec<f32>;
    /// How late a sound is when it gets here.
    fn late_ms(&self) -> f64;
    /// Why it hears nothing any more.
    fn lost(&self) -> Option<String>;
}

/// A microphone there is to choose: the computer's id for it, and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub id: String,
    pub name: String,
}

/// A take as it grows.
pub(super) struct Taking {
    take: Take,
    overview: Overview,
    at: u64,
    track: Option<u64>,
    /// The rest of the sound that plays along.
    along: Option<u64>,
    /// Where in the sound its first sample was heard, by one look after
    /// another.
    began: Vec<f64>,
}

/// The microphone, while it is on.
pub struct Recorder {
    mix: u64,
    ear: Box<dyn Ear + Send>,
    since: Instant,
    last: Instant,
    /// Anything but exact silence was heard.
    hears: bool,
    /// How loud it is now, falling, and the loudest since it was opened or
    /// the take began. 1 is the most there is.
    level: f32,
    loudest: f32,
    taking: Option<Taking>,
}

/// What is kept of the microphone while it is off.
pub(super) struct Kept {
    /// The one that was chosen; none is the system's own choice.
    pub chosen: Option<String>,
    pub inputs: Vec<Input>,
    listing: Option<ears::Listing>,
    /// The rest of the sound plays along with a take.
    pub along: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Kept { chosen: None, inputs: Vec::new(), listing: None, along: true }
    }
}

impl Recorder {
    fn new(mix: u64, ear: Box<dyn Ear + Send>) -> Self {
        let now = Instant::now();
        Recorder { mix, ear, since: now, last: now, hears: false, level: 0.0, loudest: 0.0, taking: None }
    }

    /// The sound it is on for.
    pub fn mix(&self) -> u64 {
        self.mix
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    pub fn loudest(&self) -> f32 {
        self.loudest
    }

    pub fn is_taking(&self) -> bool {
        self.taking.is_some()
    }

    /// The take so far, s.
    pub fn seconds(&self) -> f64 {
        self.taking.as_ref().map_or(0.0, |t| t.take.frames() as f64 / f64::from(t.take.rate()))
    }

    /// Whether it is open and hears nothing at all.
    pub fn is_deaf(&self) -> bool {
        !self.hears && matches!(self.ear.format(), Some(Ok(_))) && self.since.elapsed().as_secs_f64() > DEAF_S
    }

    /// The take so far as `width` columns from `from` to `to` s of it, each
    /// its lowest and highest.
    pub fn shape(&mut self, from: f64, to: f64, width: usize) -> Vec<[f32; 2]> {
        let Some(t) = &mut self.taking else { return Vec::new() };
        t.overview.work(t.take.samples(), || true);
        let rate = f64::from(t.take.rate());
        let columns = t.overview.columns(t.take.samples(), 0, from * rate, to * rate, width);
        columns.into_iter().map(|c| c.map_or([0.0; 2], |c| [c.min, c.max])).collect()
    }

    /// Where the take began, and the track it was begun on.
    pub fn place(&self) -> Option<(u64, Option<u64>)> {
        self.taking.as_ref().map(|t| (t.at, t.track))
    }

    /// Takes in what was heard. Whether a take has got as long as one can.
    fn hear(&mut self) -> bool {
        let heard = self.ear.heard();
        let gone = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        let peak = heard.iter().filter(|s| s.is_finite()).fold(0.0f32, |a, s| a.max(s.abs()));
        self.hears |= peak > 0.0;
        self.level = peak.max(self.level * 10f32.powf(-FALLS * gone / 20.0));
        self.loudest = self.loudest.max(peak);
        let Some(t) = &mut self.taking else { return false };
        t.take.append(&heard);
        t.take.frames() >= LONGEST_S * t.take.rate() as usize
    }
}

/// The middle one of `looks`. One look is out by as much as a block of the
/// device's.
fn middle(mut looks: Vec<f64>) -> Option<f64> {
    looks.sort_by(f64::total_cmp);
    looks.get(looks.len() / 2).copied()
}

/// Whether a take from `at` to `end` can go on `track`: over nothing but
/// other takes.
fn free(track: &Track, at: u64, end: u64) -> bool {
    track.clips.iter().all(|c| c.take || c.end() <= at || c.at >= end)
}

impl Mix {
    /// Puts a take in at `at`, or where its first sample was heard by
    /// `began`, on `track` when it is free there and else on one of its own.
    fn keep_take(&mut self, mut take: Take, mut at: u64, began: Option<f64>, track: Option<u64>) -> Result<u64, String> {
        let rate = f64::from(self.rate());
        if let Some(began) = began {
            let off = began - at as f64;
            if off < 0.0 {
                take.late((-off * 1000.0 / rate).min(LATEST_MS))?;
            } else {
                at += off.round() as u64;
            }
        }
        if take.frames() == 0 {
            return Err("nothing was recorded".into());
        }
        let mut key = key_of("take", &take.wave());
        let mut next = self.project().clone();
        // Two takes of silence are the same sound.
        while next.sources.contains_key(&key) {
            key.push_str("-2");
        }
        let mut pool = self.pool.clone();
        let end = at + (take.frames() as f64 * rate / f64::from(take.rate())).ceil() as u64;
        let there = track.and_then(|t| next.track(t).ok()).filter(|t| free(t, at, end)).map(|t| t.id);
        let track = there.unwrap_or_else(|| next.add_track("Recorded"));
        let count = next.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.take).count();
        let done = take.finish(&mut next, &mut pool, (track, at), &key, &format!("{key}.wav"))?;
        next.clip_mut(done.clip)?.name = format!("Take {}", count + 1);
        // What is played has to be there before it is.
        let was = std::mem::replace(&mut self.pool, pool);
        if let Err(why) = self.step("Record", None, |p| {
            *p = next;
            Ok(())
        }) {
            self.pool = was;
            return Err(why);
        }
        self.waves.insert(key, Arc::new(done.wave));
        self.stretch = None;
        self.picked = vec![done.clip];
        self.lane = Some(track);
        Ok(done.clip)
    }
}

impl App {
    /// The microphone, when it is on for sound `id`.
    pub fn mix_recorder(&self, id: u64) -> Option<&Recorder> {
        self.mixes.recorder.as_ref().filter(|r| r.mix == id)
    }

    pub fn mix_recorder_mut(&mut self, id: u64) -> Option<&mut Recorder> {
        self.mixes.recorder.as_mut().filter(|r| r.mix == id)
    }

    /// The microphones there are, which one is chosen (none is the system's
    /// choice), and whether the rest of the sound plays along with a take.
    pub fn mix_inputs(&self) -> (&[Input], Option<usize>, bool) {
        let kept = &self.mixes.kept;
        let on = kept.chosen.as_ref().and_then(|id| kept.inputs.iter().position(|i| i.id == *id));
        (&kept.inputs, on, kept.along)
    }

    /// Where the take on sound `id` has got to.
    pub(super) fn mix_taken_to(&self, id: u64) -> Option<u64> {
        let r = self.mix_recorder(id)?;
        let rate = f64::from(self.mixes.get(id).ok()?.rate());
        r.place().map(|(at, _)| at + (r.seconds() * rate).round() as u64)
    }

    /// Turns the microphone on for sound `id`, by a person's press.
    pub fn mix_listen(&mut self, id: u64, _by: ByHand) -> Result<(), String> {
        self.mixes.get(id)?;
        let ear = ears::open(self.mixes.kept.chosen.as_deref())?;
        self.mixes.kept.listing = Some(ears::list());
        self.mix_hears(id, ear);
        Ok(())
    }

    /// `ear` is on for sound `id`.
    pub(super) fn mix_hears(&mut self, id: u64, ear: Box<dyn Ear + Send>) {
        self.mix_deafen();
        self.mixes.recorder = Some(Recorder::new(id, ear));
    }

    /// Turns to microphone `to` of those there are, or the system's choice.
    /// It is on already: which one hears is still the person's.
    pub fn mix_choose_input(&mut self, to: Option<usize>, by: ByHand) -> Result<(), String> {
        let id = self.mixes.recorder.as_ref().ok_or(OFF)?.mix;
        self.mixes.kept.chosen = to.and_then(|n| self.mixes.kept.inputs.get(n)).map(|i| i.id.clone());
        self.mix_listen(id, by)
    }

    /// Whether the rest of the sound plays along with a take.
    pub fn mix_play_along(&mut self, along: bool) {
        self.mixes.kept.along = along;
    }

    /// Turns the microphone off. A take ends first and is kept.
    pub fn mix_deafen(&mut self) {
        if let Err(why) = self.mix_take_end() {
            self.error(why);
        }
        self.mixes.recorder = None;
    }

    /// Begins a take on sound `id`, at `at` or the playhead and on `track` or
    /// the picked one. Refused while the microphone is off for it.
    pub fn mix_take_begin(&mut self, id: u64, at: Option<u64>, track: Option<u64>) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        if let Some(track) = track {
            mix.project().track(track)?;
        }
        let track = track.or(mix.lane).or(mix.project().tracks.first().map(|t| t.id));
        let (at, end) = (at.unwrap_or(mix.head), mix.end());
        let recorder = match &self.mixes.recorder {
            Some(r) if r.mix == id => r,
            Some(r) => return Err(format!("the microphone is on for sound {}. Only a person can turn it on for this one, by pressing Record on the Sound screen", r.mix)),
            None => return Err(OFF.into()),
        };
        if recorder.is_taking() {
            return Err("a take is being recorded already".into());
        }
        if let Some(why) = recorder.ear.lost() {
            return Err(why);
        }
        let (rate, channels) = recorder.ear.format().ok_or("the microphone is still being opened")??;
        let take = Take::start(channels, rate)?;
        self.mix_stop(false);
        let mut along = None;
        if self.mixes.kept.along && at < end {
            self.mix_start(id, at, Some(end), at)?;
            along = self.mixes.playing.as_ref().map(|p| p.turn);
        }
        self.mixes.get_mut(id)?.head = at;
        if let Some(r) = &mut self.mixes.recorder {
            // What came before the press is not of it.
            r.ear.heard();
            r.loudest = 0.0;
            r.taking = Some(Taking { take, overview: Overview::new(channels), at, track, along, began: Vec::new() });
        }
        Ok(())
    }

    /// Ends the take, and keeps it: its clip. None when there is none.
    pub fn mix_take_end(&mut self) -> Result<Option<u64>, String> {
        let Some(r) = &mut self.mixes.recorder else { return Ok(None) };
        r.hear();
        let id = r.mix;
        let Some(t) = r.taking.take() else { return Ok(None) };
        if t.along.is_some() && self.mixes.playing.as_ref().map(|p| p.turn) == t.along {
            self.mix_stop(false);
        }
        let mix = self.mixes.get_mut(id)?;
        let clip = mix.keep_take(t.take, t.at, middle(t.began), t.track)?;
        mix.head = t.at;
        Ok(Some(clip))
    }

    /// Goes on with what the microphone hears, each frame.
    pub(super) fn mix_hear(&mut self) {
        if let Some(listing) = &self.mixes.kept.listing
            && let Some(inputs) = ears::listed(listing)
        {
            self.mixes.kept.inputs = inputs;
            self.mixes.kept.listing = None;
        }
        let Some(id) = self.mixes.recorder.as_ref().map(|r| r.mix) else { return };
        if self.mixes.get(id).is_err() {
            self.mixes.recorder = None;
            return;
        }
        if self.front_doc() != Some(Doc::Sound(id)) {
            // It is never on behind the person's back.
            self.mix_deafen();
            self.info("The microphone is off: its sound is not in front");
            return;
        }
        crate::perf::keep_drawing("microphone");
        let rate = self.mixes.get(id).map_or(0.0, |m| f64::from(m.rate()));
        let Some(r) = &mut self.mixes.recorder else { return };
        let full = r.hear();
        let wrong = r.ear.lost().or_else(|| r.ear.format().and_then(Result::err));
        let late = r.ear.late_ms() * rate / 1000.0;
        if let Some(t) = &mut r.taking
            && let Some(heard) = t.along.and_then(|turn| self.audition.heard(turn))
            && heard > t.at
        {
            // The last sample that came was heard as this played, or a
            // little before.
            let so_far = t.take.frames() as f64 * rate / f64::from(t.take.rate());
            t.began.push(heard as f64 - late - so_far);
        }
        if let Some(why) = wrong {
            self.mix_deafen();
            self.error(format!("The microphone is off: {why}"));
        } else if full {
            match self.mix_take_end() {
                Ok(_) => self.info(format!("The take ended: {} minutes is the longest there is", LONGEST_S / 60)),
                Err(why) => self.error(why),
            }
        }
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "record_tests.rs"]
pub(crate) mod tests;
