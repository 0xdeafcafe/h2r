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
use std::collections::BTreeSet;
use std::sync::Arc;

use sound_edit::overview::Overview;
use sound_edit::project::{Clip, Track};
use sound_edit::spectrogram::View;
use sound_edit::take::{self, Cleanup, CompPart, CompSettings, Take};
use timeline::host_clock::Instant;

use super::super::App;
use super::super::shell::Doc;
use super::open::key_of;
use super::{CompareSide, Mix, ears};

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
/// The longest count-in the controls can ask for, seconds.
const COUNT_IN_S: f64 = 10.0;
/// The loudest sample that still leaves a decibel of headroom.
const HOT: f32 = 0.891_250_9;

#[derive(Clone, Copy, Debug, Default)]
pub struct TakeOptions {
    /// Seconds for the person to get ready.
    pub count_in: f64,
    /// The end of a punch, in project frames.
    pub to: Option<u64>,
    /// Play the rest for this take, or use the remembered choice.
    pub along: Option<bool>,
    /// Begin another take at the same mark when the punch ends.
    pub round: bool,
}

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
    /// Input frames left in the count-in.
    count: usize,
    /// Start accompanying playback when the count-in reaches zero.
    pending_playback: bool,
    /// The punch end in project frames, if it has one.
    to: Option<u64>,
    /// The monitor clock keeps running past the last note.
    monitor_end: u64,
    /// How to start again when the punch ends.
    round: Option<TakeOptions>,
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
    last_clip: Option<u64>,
    gain_db: f64,
}

/// What is kept of the microphone while it is off.
pub(super) struct Kept {
    /// The one that was chosen; none is the system's own choice.
    pub chosen: Option<String>,
    pub inputs: Vec<Input>,
    listing: Option<ears::Listing>,
    /// The rest of the sound plays along with a take.
    pub along: bool,
    pub gain_db: f64,
}

impl Default for Kept {
    fn default() -> Self {
        Kept { chosen: None, inputs: Vec::new(), listing: None, along: true, gain_db: 0.0 }
    }
}

impl Recorder {
    fn new(mix: u64, ear: Box<dyn Ear + Send>) -> Self {
        let now = Instant::now();
        Recorder { mix, ear, since: now, last: now, hears: false, level: 0.0, loudest: 0.0, taking: None, last_clip: None, gain_db: 0.0 }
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

    /// Seconds left before the take keeps the input.
    pub fn count_in(&self) -> f64 {
        self.taking.as_ref().map_or(0.0, |t| t.count as f64 / f64::from(t.take.rate()))
    }

    pub fn last_clip(&self) -> Option<u64> {
        self.last_clip
    }

    pub fn too_loud(&self) -> bool {
        self.loudest > HOT
    }

    pub fn input_late_ms(&self) -> Option<f64> {
        self.hears.then(|| self.ear.late_ms())
    }

    pub fn alignment_ms(&self, project_rate: u32) -> Option<f64> {
        let t = self.taking.as_ref()?;
        t.first_frame().map(|first| (t.at as f64 - first) * 1000.0 / f64::from(project_rate))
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

    /// Whether the backing plays, with a possible track left out for a punch.
    pub fn monitoring(&self) -> Option<Option<u64>> {
        let take = self.taking.as_ref()?;
        (take.along.is_some() || take.pending_playback).then(|| take.to.and(take.track))
    }

    /// Takes in what was heard. Whether new samples went into a take.
    fn hear(&mut self) -> bool {
        let mut heard = self.ear.heard();
        let gain = 10_f32.powf(self.gain_db as f32 / 20.0);
        for sample in &mut heard {
            *sample *= gain;
        }
        let gone = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        let peak = heard.iter().filter(|s| s.is_finite()).fold(0.0f32, |a, s| a.max(s.abs()));
        self.hears |= peak > 0.0;
        self.level = peak.max(self.level * 10f32.powf(-FALLS * gone / 20.0));
        let Some(t) = &mut self.taking else {
            self.loudest = self.loudest.max(peak);
            return false;
        };
        let channels = t.take.channels();
        let skipped = t.count.min(heard.len() / channels);
        t.count -= skipped;
        let samples = &heard[skipped * channels..];
        if t.count > 0 {
            self.loudest = self.loudest.max(peak);
        } else if skipped > 0 {
            self.loudest = 0.0;
        }
        self.loudest = self.loudest.max(t.take.append(samples));
        !samples.is_empty()
    }
}

/// The middle one of `looks`. One look is out by as much as a block of the
/// device's.
fn middle(looks: &[f64]) -> Option<f64> {
    let mut looks = looks.to_vec();
    looks.sort_by(f64::total_cmp);
    looks.get(looks.len() / 2).copied()
}

impl Taking {
    fn first_frame(&self) -> Option<f64> {
        middle(&self.began)
    }

    fn observe(&mut self, heard: Option<u64>, input_ms: f64, project_rate: u32) {
        // Estimate the timeline location of the first frame from a few
        // distinct updates, then hold it so a long take does not drift.
        if self.began.len() < 15 && let Some(heard) = heard.filter(|&at| at > self.at) {
            let late = input_ms.clamp(0.0, LATEST_MS) * f64::from(project_rate) / 1000.0;
            let so_far = self.take.frames_at(project_rate) as f64;
            self.began.push(heard as f64 - late - so_far);
        }
    }

    fn reached_punch_end(&self, rate: u32) -> bool {
        let Some(to) = self.to else { return false };
        let first = self.first_frame().unwrap_or(self.at as f64);
        first + self.take.frames_at(rate) as f64 >= to as f64
    }
}

/// Whether a take from `at` to `end` can go on `track`: over nothing but
/// other takes.
fn free(track: &Track, at: u64, end: u64) -> bool {
    track.clips.iter().all(|c| c.take || c.end() <= at || c.at >= end)
}

impl Mix {
    /// Raw and processed panes use the same source frames and scale.
    pub fn take_picture(&mut self, id: u64, before: bool, [width, height]: [usize; 2]) -> Option<Arc<super::Picture>> {
        let (clip, audio, start) = if before {
            let clip = self.project().clip(id).ok()?.clone();
            let source = self.pool.get(&clip.source)?.clone();
            let start = clip.from as f64;
            (clip, source, start)
        } else {
            self.plays(id)?
        };
        let [low_hz, high_hz] = self.look.ends(audio.rate());
        let frames = if before { clip.len } else { clip.frames() };
        let view = View { from: start, to: start + frames as f64, width, height, low_hz, high_hz, scale: self.look.scale };
        let gains = super::gains(&clip, 0.0, clip.frames() as f64, width).map(|g| g as f32).collect();
        let key = if before { u64::MAX - id } else { id };
        let (picture, whole) = self.spectra.picture(key, &audio, view, gains).ok()?;
        self.drawn &= whole;
        Some(picture)
    }

    pub fn take_raw_peaks(&mut self, id: u64, width: usize) -> Option<Vec<[f32; 2]>> {
        let clip = self.project().clip(id).ok()?.clone();
        let source = self.pool.get(&clip.source)?.clone();
        let overview = self.overviews.get(&source);
        self.drawn &= overview.frames() >= source.frames();
        let mut peaks = vec![[0.0_f32; 2]; width];
        for side in 0..source.channels() {
            let points = overview.columns(source.samples(), side, clip.from as f64, (clip.from + clip.len) as f64, width);
            for (p, point) in peaks.iter_mut().zip(points) {
                if let Some(point) = point {
                    *p = [p[0].min(point.min), p[1].max(point.max)];
                }
            }
        }
        Some(peaks)
    }
    /// The unprocessed peak of a range on a take, in dBFS.
    pub fn take_peak_db(&self, id: u64) -> Option<f64> {
        let clip = self.project().clip(id).ok()?;
        let source = self.pool.get(&clip.source)?;
        let channels = source.channels();
        let from = usize::try_from(clip.from).ok()?.checked_mul(channels)?;
        let to = usize::try_from(clip.from.checked_add(clip.len)?).ok()?.checked_mul(channels)?;
        let peak = source.samples().get(from..to)?.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        (peak > 0.0).then(|| 20.0 * f64::from(peak).log10())
    }

    /// Puts at most the recorded part of a punch in place. Without a punch
    /// the take goes on the picked track when it is free, or a new track.
    fn keep_take(&mut self, mut take: Take, mut at: u64, began: Option<f64>, track: Option<u64>, to: Option<u64>) -> Result<u64, String> {
        let rate = f64::from(self.rate());
        if let Some(began) = began {
            let off = began - at as f64;
            if off < 0.0 {
                take.late((-off * 1000.0 / rate).min(LATEST_MS))?;
            } else {
                at = at.checked_add(off.round() as u64).ok_or("the take is too far along the timeline")?;
            }
        }
        if let Some(to) = to {
            let available = to.checked_sub(at).filter(|&n| n > 0).ok_or("no part of the recording fell inside the punch")?;
            let frames = (u128::from(available) * u128::from(take.rate())).div_ceil(u128::from(self.rate()));
            take.truncate(frames.min(usize::MAX as u128) as usize);
        }
        let frames = take.frames_at(self.rate()) as u64;
        if frames == 0 {
            return Err("nothing was recorded".into());
        }
        let wave = take.wave();
        let mut key = key_of("take", &wave);
        let mut next = self.project().clone();
        // Two takes of silence are the same sound.
        while next.sources.contains_key(&key) {
            key.push_str("-2");
        }
        let mut pool = self.pool.clone();
        let end = at.checked_add(frames).ok_or("the take is too far along the timeline")?;
        let actual_end = to.map_or(end, |to| end.min(to));
        let there = track.and_then(|t| next.track(t).ok()).filter(|t| to.is_some() || free(t, at, end)).map(|t| t.id);
        let track = there.unwrap_or_else(|| next.add_track("Recorded"));
        let count = next.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.take)
            .map(|c| c.source.as_str()).collect::<BTreeSet<_>>().len();
        if to.is_some() {
            take::punch(&mut next, track, at, actual_end)?;
        }
        let done = Take::finish_wave(wave, &mut next, &mut pool, (track, at), &key, &format!("{key}.wav"), to)?;
        next.clip_mut(done.clip)?.name = format!("Take {}", count + 1);
        // What is played has to be there before it is.
        let was = std::mem::replace(&mut self.pool, pool);
        if let Err(why) = self.step(if to.is_some() { "Punch in" } else { "Record" }, None, |p| {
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

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Why the recording page cannot open a capture device on this host.
    pub fn mix_capture_refusal(&self) -> Option<&'static str> {
        #[cfg(not(feature = "native"))]
        return Some(ears::NOT_HERE);
        #[cfg(feature = "native")]
        None
    }

    /// The microphone, when it is on for sound `id`.
    /// A sound is recorded into, or about to be: nothing of ick's own may be
    /// heard.
    pub(crate) fn mix_listens(&self) -> bool {
        self.mixes.recorder.is_some()
    }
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

    /// Refresh the list of capture devices without opening any of them.
    pub fn mix_list_inputs(&mut self) {
        if self.mixes.kept.listing.is_none() {
            self.mixes.kept.listing = Some(ears::list());
        }
    }

    /// Digital gain before the recording's meter and samples.
    pub fn mix_input_gain_db(&self) -> f64 {
        self.mixes.kept.gain_db
    }

    pub fn mix_set_input_gain_db(&mut self, gain_db: f64) -> Result<(), String> {
        if !(-60.0..=24.0).contains(&gain_db) {
            return Err("microphone gain must be between -60 and +24 dB".into());
        }
        self.mixes.kept.gain_db = gain_db;
        if let Some(recorder) = &mut self.mixes.recorder {
            recorder.gain_db = gain_db;
        }
        Ok(())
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
        let mut recorder = Recorder::new(id, ear);
        recorder.gain_db = self.mixes.kept.gain_db;
        self.mixes.recorder = Some(recorder);
    }

    /// Turns to microphone `to` of those there are, or the system's choice.
    pub fn mix_choose_input(&mut self, to: Option<usize>, _by: ByHand) -> Result<(), String> {
        let id = self.mixes.recorder.as_ref().ok_or(OFF)?.mix;
        self.mix_armed_input(id, to)
    }

    /// The person picked this input. It can arm the microphone for this sound.
    pub fn mix_pick_input(&mut self, id: u64, to: Option<usize>, _by: ByHand) -> Result<(), String> {
        if self.mix_recorder(id).is_some() {
            return self.mix_armed_input(id, to);
        }
        if self.front_mix() != Some(id) {
            return Err("bring its Sound screen to the front to choose an input".into());
        }
        let chosen = to.map(|n| {
            self.mixes.kept.inputs.get(n).map(|i| i.id.clone()).ok_or("that microphone is not in the list")
        }).transpose()?;
        let ear = ears::open(chosen.as_deref())?;
        self.mixes.kept.chosen = chosen;
        self.mix_list_inputs();
        self.mix_hears(id, ear);
        Ok(())
    }

    /// Changes the device within a local arm. Open it before replacing the
    /// active ear so a refused device choice preserves the current arm.
    fn mix_armed_input(&mut self, id: u64, to: Option<usize>) -> Result<(), String> {
        let recorder = self.mix_recorder(id).ok_or(OFF)?;
        if self.front_mix() != Some(id) {
            return Err("bring its Sound screen to the front to choose an input".into());
        }
        if recorder.is_taking() {
            return Err("end the take before changing the microphone".into());
        }
        let chosen = to.map(|n| {
            self.mixes.kept.inputs.get(n).map(|i| i.id.clone()).ok_or("that microphone is not in the list")
        }).transpose()?;
        if self.mixes.kept.chosen == chosen && recorder.ear.lost().is_none() {
            return Ok(());
        }
        let ear = ears::open(chosen.as_deref())?;
        self.mixes.kept.chosen = chosen;
        self.mixes.kept.listing = Some(ears::list());
        self.mix_hears(id, ear);
        Ok(())
    }

    /// An API caller may confirm the current device but cannot open another.
    pub fn mix_confirm_input(&self, id: u64, to: Option<usize>) -> Result<(), String> {
        self.mix_recorder(id).ok_or(OFF)?;
        let wanted = to.map(|index| self.mixes.kept.inputs.get(index).map(|input| input.id.as_str())
            .ok_or("that microphone is not in the list")).transpose()?;
        if self.mixes.kept.chosen.as_deref() == wanted {
            Ok(())
        } else {
            Err("Only a person can open a different microphone by picking it in the Sound window".into())
        }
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

    /// Begins a take on sound `id` with the remembered monitoring setting.
    pub fn mix_take_begin(&mut self, id: u64, at: Option<u64>, track: Option<u64>) -> Result<(), String> {
        self.mix_take_begin_with(id, at, track, TakeOptions::default())
    }

    /// Begins a take at the playhead or `at`. Only the person can arm the
    /// microphone. A punch records up to `options.to` on the chosen track.
    pub fn mix_take_begin_with(&mut self, id: u64, at: Option<u64>, track: Option<u64>, options: TakeOptions) -> Result<(), String> {
        let recorder = match &self.mixes.recorder {
            Some(r) if r.mix == id => r,
            Some(r) => return Err(format!("the microphone is on for sound {}. Only a person can turn it on for this one, by pressing Record on the Sound screen", r.mix)),
            None => return Err(OFF.into()),
        };
        if self.front_mix() != Some(id) {
            return Err("bring its Sound screen to the front to record".into());
        }
        if recorder.is_taking() {
            return Err("a take is being recorded already".into());
        }
        if !(0.0..=COUNT_IN_S).contains(&options.count_in) {
            return Err("the count-in must be between 0 and 10 seconds".into());
        }
        let mix = self.mixes.get(id)?;
        if let Some(track) = track {
            mix.project().track(track)?;
        }
        let track = track.or(mix.lane).or(mix.project().tracks.first().map(|t| t.id));
        let at = at.unwrap_or(mix.head);
        if let Some(to) = options.to {
            if to <= at || to - at > u64::from(mix.rate()) * LONGEST_S as u64 {
                return Err("choose a punch stretch longer than zero and up to ten minutes".into());
            }
            if let Some(track) = track {
                take::punch_clips(mix.project(), track, at, to)?;
            }
        }
        if options.round && options.to.is_none() {
            return Err("choose a stretch before recording another take each round".into());
        }
        let end = mix.end();
        let monitor_end = at.checked_add(u64::from(mix.rate()) * (LONGEST_S as u64 + 1))
            .ok_or("the take starts too far along the timeline")?;
        if let Some(why) = recorder.ear.lost() {
            return Err(why);
        }
        let (rate, channels) = recorder.ear.format().ok_or("the microphone is still being opened")??;
        let take = Take::start(channels, rate)?;
        let count = (options.count_in * f64::from(rate)).round() as usize;
        let monitoring = options.along.unwrap_or(self.mixes.kept.along) && at < end;
        self.mix_stop(false);
        let mut along = None;
        if monitoring && count == 0 {
            self.mix_record_play(id, at, monitor_end, options.to.and(track))?;
            along = self.mixes.playing.as_ref().map(|p| p.turn);
        }
        self.mixes.get_mut(id)?.head = at;
        if let Some(r) = &mut self.mixes.recorder {
            // What came before the press is not of it.
            r.ear.heard();
            r.loudest = 0.0;
            r.last_clip = None;
            r.taking = Some(Taking {
                take, overview: Overview::new(channels), at, track, along,
                began: Vec::new(), count, pending_playback: monitoring && count > 0, to: options.to, monitor_end,
                round: options.round.then_some(TakeOptions { count_in: 0.0, ..options }),
            });
        }
        Ok(())
    }

    /// Ends the take, and keeps it: its clip. None when there is none.
    pub fn mix_take_end(&mut self) -> Result<Option<u64>, String> {
        let Some(r) = &mut self.mixes.recorder else { return Ok(None) };
        let appended = r.hear();
        let id = r.mix;
        let late = r.ear.late_ms();
        let Some(mut t) = r.taking.take() else { return Ok(None) };
        if appended {
            let heard = t.along.and_then(|turn| self.audition.heard(turn));
            t.observe(heard, late, self.mixes.get(id)?.rate());
        }
        if t.along.is_some() && self.mixes.playing.as_ref().map(|p| p.turn) == t.along {
            self.mix_stop(false);
        }
        if t.count > 0 || t.take.frames() == 0 {
            return Ok(None);
        }
        let (track, warning) = match (t.track, t.to) {
            (Some(track), Some(to)) => match take::punch_clips(self.mixes.get(id)?.project(), track, t.at, to) {
                Ok(_) => (Some(track), None),
                Err(why) => (None, Some(why)),
            },
            (track, _) => (track, None),
        };
        let first = t.first_frame();
        t.take.truncate(LONGEST_S * t.take.rate() as usize);
        let mix = self.mixes.get_mut(id)?;
        let clip = mix.keep_take(t.take, t.at, first, track, t.to)?;
        mix.head = t.at;
        if let Some(recorder) = &mut self.mixes.recorder {
            recorder.last_clip = Some(clip);
        }
        if let Some(why) = warning {
            self.info(format!("The take is on a track of its own: {why}"));
        }
        Ok(Some(clip))
    }

    /// Drops only the unfinished take. The person's microphone stays armed.
    pub fn mix_take_cancel(&mut self, id: u64) -> Result<(), String> {
        let recorder = self.mixes.recorder.as_mut().filter(|r| r.mix == id).ok_or(OFF)?;
        let take = recorder.taking.take().ok_or("no take is being recorded")?;
        if take.along.is_some() && self.mixes.playing.as_ref().map(|p| p.turn) == take.along {
            self.mix_stop(false);
        }
        Ok(())
    }

    /// Choose parts of already recorded takes in one undoable edit.
    pub fn mix_take_comp(&mut self, id: u64, choices: &[CompPart]) -> Result<Vec<u64>, String> {
        let mix = self.mixes.get_mut(id)?;
        let ids = mix.step("Choose take parts", None, |project| take::comp(project, choices))?;
        mix.picked.clone_from(&ids);
        self.mix_follow(id);
        Ok(ids)
    }

    /// Prepare and place the chosen parts, with measured joins and levels if requested.
    pub fn mix_place_comp(&mut self, id: u64, choices: &[CompPart], join_ms: f64, mut settings: CompSettings) -> Result<Vec<u64>, String> {
        if !(0.0..=100.0).contains(&join_ms) {
            return Err("Join duration must be between 0 and 100 ms".into());
        }
        let mix = self.mixes.get_mut(id)?;
        settings.join_frames = (join_ms * f64::from(mix.rate()) / 1000.0).round() as u64;
        let pool = mix.pool.clone();
        let ids = mix.step("Choose take parts", None, |project| take::place_comp(project, &pool, choices, settings))?;
        mix.picked.clone_from(&ids);
        self.mix_follow(id);
        Ok(ids)
    }

    /// Hear a proposed comp in isolation without committing the parts.
    pub fn mix_audition_comp(&mut self, id: u64, choices: &[CompPart], join_ms: f64, mut settings: CompSettings) -> Result<(), String> {
        if self.mix_recorder(id).is_some_and(|r| r.is_taking()) {
            return Err("Stop the recording to audition the best parts".into());
        }
        if !(0.0..=100.0).contains(&join_ms) {
            return Err("Join duration must be between 0 and 100 ms".into());
        }
        let mix = self.mixes.get(id)?;
        settings.join_frames = (join_ms * f64::from(mix.rate()) / 1000.0).round() as u64;
        let mut project = mix.project().clone();
        let chosen = take::place_comp(&mut project, &mix.pool, choices, settings)?;
        let bounds = project.span_of(&chosen)?;
        for track in &mut project.tracks {
            track.solo = false;
            track.mute = false;
            for clip in &mut track.clips {
                clip.mute = !chosen.contains(&clip.id);
            }
        }
        let mut player = mix.mixer().ok_or("The sources are still being read")?.clone();
        player.update(&project, &mix.pool)?;
        self.mix_play_parts(id, player, bounds.from, bounds.to)
    }

    /// Hear just one take without changing what plays in the edit.
    pub fn mix_take_hear(&mut self, id: u64, clip: u64) -> Result<(), String> {
        let (mixer, from, to) = self.take_mixer(id, clip, false)?;
        self.mix_play_compared(id, mixer, from, to, 0.0)
    }

    /// Both sides of the take played alone, optionally with matched loudness.
    pub fn mix_take_compare(&mut self, id: u64, clip: u64, from: Option<u64>, side: Option<CompareSide>, matched: bool)
        -> Result<sound_edit::mix::Comparison, String>
    {
        let (before, at, to) = self.take_mixer(id, clip, true)?;
        let (after, _, _) = self.take_mixer(id, clip, false)?;
        if after.catching_up() {
            return Err("The effects are still being worked out".into());
        }
        let measured = sound_edit::mix::Comparison::measure(&before, &after, at, to)?;
        if let Some(side) = side {
            let (sound, gain) = match side {
                CompareSide::Before => (before, measured.before.gain_db),
                CompareSide::After => (after, measured.after.gain_db),
            };
            let start = from.unwrap_or(at).clamp(at, to.saturating_sub(1).max(at));
            self.mix_play_compared(id, sound, start, to, if matched { gain } else { 0.0 })?;
        }
        Ok(measured)
    }

    fn take_mixer(&self, id: u64, clip: u64, before: bool) -> Result<(sound_edit::Mixer, u64, u64), String> {
        if self.mix_recorder(id).is_some_and(Recorder::is_taking) {
            return Err("Finish recording before listening to another take".into());
        }
        let mix = self.mixes.get(id)?;
        let mut project = mix.project().clone();
        let selected = project.clip(clip).ok().filter(|clip| clip.take).ok_or("Choose a recorded take")?;
        let (from, to) = (selected.at, selected.end());
        for track in &mut project.tracks {
            track.solo = false;
            track.mute = false;
            track.clips.retain(|candidate| candidate.id == clip);
        }
        let selected = project.clip_mut(clip)?;
        selected.mute = false;
        if before {
            for effect in &mut selected.effects.slots {
                effect.on = false;
            }
        }
        let mut mixer = mix.mixer().ok_or("The sources are still being read")?.clone();
        mixer.update(&project, &mix.pool)?;
        Ok((mixer, from, to))
    }

    /// Propose the least noisy full take on the chosen track.
    pub fn mix_take_pick(&self, id: u64, track: u64) -> Result<CompPart, String> {
        let mix = self.mixes.get(id)?;
        let score = |clip: &Clip| {
            let source = mix.pool.get(&clip.source)?;
            let quiet = take::analyse(source, &clip.source, clip.from, clip.len).ok()?.floor_db?;
            let peak = mix.take_peak_db(clip.id)?;
            Some((peak - quiet, clip.len))
        };
        let clip = mix.project().track(track)?.clips.iter()
            .filter(|clip| clip.take && clip.len > 0 && clip.frames() == clip.len)
            .filter_map(|clip| Some((clip, score(clip)?)))
            .max_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
            .map(|(clip, _)| clip).ok_or("There is no take with measurable signal and room noise on this track")?;
        Ok(CompPart { clip: clip.id, from: clip.at, to: clip.end() })
    }

    /// Measure the raw recording, and optionally add the suggested effects.
    pub fn mix_take_clean(&mut self, id: u64, clip: u64, apply: bool) -> Result<Cleanup, String> {
        let mix = self.mixes.get_mut(id)?;
        let clip = mix.project().clip(clip)?;
        if !clip.take {
            return Err("choose a recorded take to clean up".into());
        }
        let sound = mix.pool.get(&clip.source).ok_or("the recording is still being read")?;
        let profile = take::analyse(sound, &clip.source, clip.from, clip.len)?;
        let clip_id = clip.id;
        if apply {
            mix.step("Clean up take", None, |project| {
                project.clip_mut(clip_id)?.effects.slots.extend(profile.effects.slots.iter().cloned());
                Ok(())
            })?;
            self.mix_follow(id);
        }
        Ok(profile)
    }

    /// Take out the most recent chain suggested for this take, preserving
    /// later edits and effects of other kinds.
    pub fn mix_take_reset_cleanup(&mut self, id: u64, clip: u64) -> Result<(), String> {
        let profile = self.mix_take_clean(id, clip, false)?;
        let count = profile.effects.slots.len();
        if count == 0 {
            return Err("This take has no cleanup effects to put back".into());
        }
        let mix = self.mixes.get_mut(id)?;
        mix.step("Put back take cleanup", None, |project| {
            let chain = &mut project.clip_mut(clip)?.effects.slots;
            let from = chain.windows(count).rposition(|slots| slots.iter().zip(&profile.effects.slots).all(|(a, b)| a.effect == b.effect))
                .ok_or("The cleanup effects were removed or edited")?;
            chain.drain(from..from + count);
            Ok(())
        })?;
        self.mix_follow(id);
        Ok(())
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
        let Ok(mix) = self.mixes.get(id) else { return };
        let rate = mix.rate();
        let Some(r) = &mut self.mixes.recorder else { return };
        let appended = r.hear();
        let wrong = r.ear.lost().or_else(|| r.ear.format().and_then(Result::err));
        let late = r.ear.late_ms();
        let (mut punch, mut full, mut launch, mut round) = (false, false, None, None);
        if let Some(t) = &mut r.taking {
            let played = t.along.and_then(|turn| self.audition.heard(turn));
            if appended {
                t.observe(played, late, rate);
            }
            full = t.take.frames() >= LONGEST_S * t.take.rate() as usize;
            punch = t.reached_punch_end(rate);
            if punch {
                round = t.round.map(|options| (t.at, t.track, options));
            }
            if t.count == 0 && t.pending_playback {
                t.pending_playback = false;
                launch = Some((t.at, t.monitor_end, t.to.and(t.track)));
            }
        }
        if let Some(why) = wrong {
            self.mix_deafen();
            self.error(format!("The microphone is off: {why}"));
        } else if punch || full {
            match self.mix_take_end() {
                Ok(_) if punch => {
                    if let Some((at, track, options)) = round {
                        if let Err(why) = self.mix_take_begin_with(id, Some(at), track, options) {
                            self.error(format!("Another take could not start: {why}"));
                        }
                    } else {
                        self.info("The take reached the end of the punch");
                    }
                }
                Ok(_) => self.info(format!("The take ended: {} minutes is the longest there is", LONGEST_S / 60)),
                Err(why) => self.error(why),
            }
        } else if let Some((at, monitor_end, without)) = launch {
            match self.mix_record_play(id, at, monitor_end, without) {
                Ok(()) => {
                    let turn = self.mixes.playing.as_ref().map(|p| p.turn);
                    if let Some(t) = self.mixes.recorder.as_mut().and_then(|r| r.taking.as_mut()) {
                        t.along = turn;
                    }
                }
                Err(why) => {
                    if let Err(keep) = self.mix_take_end() {
                        self.error(keep);
                    }
                    self.error(format!("The other tracks could not play: {why}"));
                }
            }
        }
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "record_tests.rs"]
pub(crate) mod tests;
