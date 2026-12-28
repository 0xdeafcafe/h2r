//! Local capture and the Lips document transaction for a face take.

use std::sync::{Arc, mpsc};

use body_camera::face::{Event, Session};
use body_camera::{From, Picture};
use map::TagId;
use mocap::face::{
    self, Audio, AudioCue, Calibration, Channel, Clean, FaceTake, Live, Overlay, PoseBinding, Sample,
    SourceTrack, Stretch, Track, Tracks,
};
use serde::Serialize;
use sound_edit::lipsync::Class;
use sound_edit::mouth;
use sound_edit::words::{self, Amounts, Shape, Word};
use sound_edit::Wave;

use super::audition::Clip;
use super::lips::{self, Front};
use super::App;

const STEP: f64 = 1.0 / mocap::FPS as f64;
const LONGEST: f64 = 32_768.0 * STEP;

#[derive(Default)]
pub struct Bench {
    armed: Option<From>,
    recording: Option<Capture>,
    cleaning: Option<mpsc::Receiver<Result<Ready, String>>>,
    takes: Vec<Ready>,
    picked: Option<u64>,
    last_id: u64,
    why: Option<String>,
    live: Live,
    pub picture: Option<Picture>,
    pub expression: Option<Sample>,
    pub placement: Option<Overlay>,
    pub voice_peak: f32,
    /// Camera only. A silent pause counts after speech has started.
    pub stop_when_quiet: bool,
    head_size: Option<[f32; 2]>,
}

struct Capture {
    id: u64,
    session: Session,
    take: FaceTake,
    first: Option<f64>,
    calibration: Option<Calibration>,
    stopping: bool,
    speech: Option<Speech>,
}

#[derive(Default)]
struct Speech {
    ambient: f32,
    spoken: f64,
    last: Option<f64>,
}

impl Speech {
    fn quiet(&mut self, audio: &Audio, calibration_ends: f64) -> bool {
        let duration = audio.pcm.len() as f64 / f64::from(audio.rate);
        let end = audio.time + duration;
        if audio.pcm.is_empty() || !end.is_finite() { return false; }
        let mean = audio.pcm.iter().map(|&sample| {
            let value = f32::from(sample) / 32768.0;
            value * value
        }).sum::<f32>() / audio.pcm.len() as f32;
        let level = mean.sqrt();
        if end <= calibration_ends {
            self.ambient += (level - self.ambient) * 0.1;
            return false;
        }
        if level >= (3.0 * self.ambient).clamp(0.006, 0.08) {
            self.spoken += duration;
            self.last = Some(end);
        }
        self.spoken >= 0.14 && self.last.is_some_and(|last| end - last >= 0.8)
    }
}

struct Ready {
    id: u64,
    take: FaceTake,
    thumbnail: Option<Picture>,
    tracks: Tracks,
    voice: Option<Wave>,
    sound: Option<Vec<Track>>,
}

#[derive(Serialize)]
pub struct State<'a> {
    pub phase: &'static str,
    pub why: Option<&'a str>,
    pub seconds: f64,
    pub ticks: usize,
    pub guessed_mouth_ticks: usize,
    pub voice: bool,
    pub take: Option<u64>,
    pub takes: Vec<Taken>,
}

#[derive(Serialize)]
pub struct Taken {
    pub id: u64,
    pub ticks: usize,
    pub guessed_mouth_ticks: usize,
    pub voice: bool,
}

#[derive(Serialize)]
pub struct Used {
    ticks: usize,
    facial_bytes: usize,
    head_ticks: usize,
    message: &'static str,
}

impl Bench {
    pub fn busy(&self) -> bool {
        self.recording.is_some() || self.cleaning.is_some()
    }

    /// Called by the human-facing capture control. Arming alone leaves the
    /// devices closed. The agent surface cannot arm a source.
    pub fn arm(&mut self, source: From) -> Result<(), String> {
        if self.busy() {
            return Err("Finish the current face recording first.".into());
        }
        self.armed = Some(source);
        self.why = None;
        Ok(())
    }

    pub fn disarm(&mut self) {
        self.armed = None;
    }

    pub fn record(&mut self) -> Result<(), String> {
        let source = self.armed.take().ok_or("Arm face capture in Studio before recording.")?;
        let source_id = match &source {
            From::Camera(id) => mocap::Source::Camera(id.clone()),
            From::File(path) => mocap::Source::File(path.display().to_string()),
        };
        let speech = (self.stop_when_quiet && matches!(&source, From::Camera(_)))
            .then(Speech::default);
        let session = Session::start(source)?;
        self.why = None;
        self.last_id += 1;
        self.recording = Some(Capture {
            id: self.last_id,
            session,
            take: FaceTake { source: source_id, observations: Vec::new(), audio: Vec::new() },
            first: None,
            calibration: None,
            stopping: false,
            speech,
        });
        (self.picture, self.expression, self.placement) = (None, None, None);
        self.voice_peak = 0.0;
        self.live = Live::default();
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        let capture = self.recording.as_mut().ok_or("There is no face recording to stop.")?;
        capture.stopping = true;
        capture.session.stop();
        Ok(())
    }

    /// Escape takes the recording out of the bench and releases its source.
    pub fn discard_recording(&mut self) -> Result<(), String> {
        self.recording.take().ok_or("There is no face recording to discard.")?;
        (self.picture, self.expression, self.placement) = (None, None, None);
        Ok(())
    }

    /// Character bounds in its own units, from the portrait renderer.
    pub fn set_head_size(&mut self, size: Option<[f32; 2]>) {
        self.head_size = size;
    }

    pub fn state(&self) -> State<'_> {
        let recording = self.recording.as_ref();
        let ready = self.selected().filter(|_| recording.is_none() && self.cleaning.is_none());
        let seconds = recording
            .and_then(|capture| Some(capture.take.observations.last()?.time - capture.first?))
            .or_else(|| ready.map(|ready| ready.tracks.samples.len() as f64 * STEP))
            .unwrap_or_default();
        let phase = match (recording, self.cleaning.is_some(), self.armed.is_some(), ready) {
            (Some(c), _, _, _) if c.stopping => "stopping",
            (Some(c), _, _, _) if c.calibration.is_some() => "recording",
            (Some(_), _, _, _) if seconds >= 1.0 => "open_wide",
            (Some(_), _, _, _) => "relax",
            (_, true, _, _) => "cleaning",
            (_, _, true, _) => "armed",
            _ if self.why.is_some() => "refused",
            (_, _, _, Some(_)) => "ready",
            _ => "idle",
        };
        State {
            phase,
            seconds,
            why: self.why.as_deref(),
            ticks: ready.map_or(0, |take| take.tracks.samples.len()),
            guessed_mouth_ticks: ready.map_or(0, |take| {
                take.tracks.samples.iter().filter(|s| s.guessed & 1 != 0).count()
            }),
            voice: recording.map_or_else(
                || ready.is_some_and(|take| take.voice.is_some()),
                |capture| !capture.take.audio.is_empty(),
            ),
            take: if self.busy() { Some(self.last_id) } else { self.picked },
            takes: self.takes().collect(),
        }
    }

    fn selected(&self) -> Option<&Ready> {
        self.takes.iter().find(|take| Some(take.id) == self.picked)
    }

    pub fn takes(&self) -> impl Iterator<Item = Taken> + '_ {
        self.takes.iter().map(|take| Taken {
            id: take.id,
            ticks: take.tracks.samples.len(),
            guessed_mouth_ticks: take.tracks.samples.iter().filter(|s| s.guessed & 1 != 0).count(),
            voice: take.voice.is_some(),
        })
    }

    pub fn select(&mut self, id: u64) -> Result<(), String> {
        if self.busy() { return Err("Finish the current face recording first.".into()); }
        if !self.takes.iter().any(|take| take.id == id) { return Err(format!("There is no face take {id}.")); }
        self.why = None;
        self.picked = Some(id);
        Ok(())
    }

    pub fn thumbnail(&self, id: u64) -> Option<&Picture> {
        self.takes.iter().find(|take| take.id == id)?.thumbnail.as_ref()
    }

    pub fn tracks(&self) -> Option<&Tracks> {
        self.selected().map(|ready| &ready.tracks)
    }

    pub fn raw_take(&self) -> Option<&FaceTake> {
        self.selected().map(|ready| &ready.take)
    }

    pub fn voice(&self) -> Option<&Wave> {
        self.selected()?.voice.as_ref()
    }
}

impl App {
    pub fn face_take_tick(&mut self) {
        let bench = &mut self.face_take;
        if let Some(cleaning) = &bench.cleaning {
            let result = match cleaning.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("The face take could not be cleaned.".into()),
            };
            bench.cleaning = None;
            match result {
                Ok(ready) => {
                    bench.picked = Some(ready.id);
                    bench.takes.push(ready);
                }
                Err(why) => bench.why = Some(why),
            }
        }
        for _ in 0..96 {
            let Some(capture) = &mut bench.recording else { break };
            let Some(event) = capture.session.next() else { break };
            match event {
                Event::Frame { observation, picture } => {
                    let time = observation.time;
                    let first = *capture.first.get_or_insert(time);
                    if time - first >= LONGEST + Calibration::SECONDS {
                        bench.why = Some("The face take is longer than the game can play.".into());
                        bench.recording = None;
                        break;
                    }
                    if capture.calibration.is_none() && time - first >= Calibration::SECONDS {
                        match Calibration::from_observations(&capture.take.observations, first) {
                            Ok(calibration) => capture.calibration = Some(calibration),
                            Err(why) => {
                                bench.why = Some(why);
                                bench.recording = None;
                                break;
                            }
                        }
                    }
                    if let Some(face) = &observation.face {
                        let head = bench.head_size.unwrap_or([0.0; 2]);
                        (bench.expression, bench.placement) = bench.live.update(face, capture.calibration.as_ref(), head);
                    } else {
                        (bench.expression, bench.placement) = (None, None);
                    }
                    bench.picture = Some(picture);
                    capture.take.observations.push(observation);
                }
                Event::Audio(audio) => {
                    bench.voice_peak = audio.pcm.iter().map(|sample| sample.unsigned_abs())
                        .max().map_or(0.0, |peak| f32::from(peak) / 32768.0);
                    if let Some(first) = capture.first
                        && let Some(speech) = &mut capture.speech
                        && !capture.stopping
                        && speech.quiet(&audio, first + Calibration::SECONDS)
                    {
                        capture.stopping = true;
                        capture.session.stop();
                    }
                    capture.take.audio.push(audio);
                }
                Event::Ended => {
                    let capture = bench.recording.take().expect("an active capture");
                    let thumbnail = bench.picture.clone();
                    let (send, receive) = mpsc::sync_channel(1);
                    match std::thread::Builder::new().name("clean-face-take".into()).spawn(move || {
                        let _ = send.send(finish(capture, thumbnail));
                    }) {
                        Ok(_) => bench.cleaning = Some(receive),
                        Err(why) => bench.why = Some(format!("The face take could not be cleaned. {why}")),
                    }
                    break;
                }
                Event::Refused(why) => {
                    bench.recording = None;
                    bench.why = Some(why);
                    break;
                }
            }
        }
    }

    /// Audition the recorded voice locally on the existing Sound output.
    pub fn face_take_play_voice(&mut self) -> Result<(), String> {
        let wave = self.face_take.voice()
            .ok_or("This face take has no recorded voice.")?;
        let clip = Clip { rate: wave.rate, channels: wave.channels, pcm: Arc::from(wave.pcm.as_slice()) };
        self.sound_play_clip(&clip).map(drop).map_err(lips::refused)
    }

    /// Put head rotation on one node of an existing body or cutscene clip.
    /// The clip can be an additive overlay or the character's base motion.
    pub fn face_take_key_head(
        &mut self,
        document: u64,
        node: usize,
        first: usize,
        model: Option<&str>,
    ) -> Result<usize, String> {
        use anim_edit::{Interp, Key};
        use tags::anim_keys::Kind::Rotation;

        let tracks = self.face_take.tracks().ok_or("Clean a face take before using its head turn.")?;
        if !tracks.samples.iter().any(|sample| sample.confidence[6] > 0.0) {
            return Err("The face take has no measured head turn.".into());
        }
        let turns = tracks.head();
        let clip = self.anim_doc(document).map_err(|why| why.to_string())?;
        let end = first.checked_add(turns.len()).filter(|&end| end <= clip.frames())
            .ok_or("The head turn does not fit in the animation from that frame.")?;
        if node >= clip.nodes().len() {
            return Err("Choose a head node in this animation.".into());
        }
        let overlay = self.anim_doc_overlay(document).map_err(|why| why.to_string())?;
        let identity = [0.0, 0.0, 0.0, 1.0];
        let rest = if !overlay && clip.keys(node, Rotation).is_empty() {
            self.anim_rest(document, model).map_err(|why| why.to_string())?
                .and_then(|(_, nodes)| nodes.get(node).map(|node| node.rotation))
                .ok_or("Choose a model with a rest pose for this head node.")?
        } else {
            identity
        };
        let clip = self.anim_doc_mut(document).map_err(|why| why.to_string())?;
        let mut keys = clip.keys(node, Rotation).to_vec();
        keys.retain(|key| key.frame < first || key.frame >= end);
        let base = |frame| clip.value_at(node, Rotation, frame as f32).unwrap_or(rest);
        let key = |frame, value| Key { frame, value, interp: Interp::Linear, tangent: [0.0; 4] };
        for boundary in [first.checked_sub(1), (end < clip.frames()).then_some(end)].into_iter().flatten() {
            if clip.key(node, Rotation, boundary).is_none() {
                keys.push(key(boundary, base(boundary)));
            }
        }
        keys.extend(turns.into_iter().enumerate().map(|(i, turn)| {
            let frame = first + i;
            key(frame, face::head_rotation(base(frame), turn))
        }));
        keys.sort_unstable_by_key(|key| key.frame);
        let since = clip.step_serial();
        clip.replace_keys(node, Rotation, keys, None)?;
        clip.name_step(since, "Use captured head turn");
        Ok(end - first)
    }

    pub fn face_take_use(
        &mut self,
        tag: TagId,
        take: Option<lips::Take>,
        stretches: &[Stretch],
        binding: &[PoseBinding],
    ) -> Result<Used, String> {
        if !self.shown_tags().tag(tag).is_some_and(|t| t.group.0 == *b"snd!") {
            return Err("Choose a sound tag for the face take.".into());
        }
        if self.face_take.busy() || self.face_take.selected().is_none() {
            return Err("Record and clean a face take before using it.".into());
        }
        self.lips_follow(tag);
        if let Some(take) = take { self.lips.show(take); }
        let line = match self.lips_front() {
            Front::Here(line) => line,
            Front::Silent(why) | Front::Unread(why) => return Err(why),
        };
        if let Some(why) = &line.why { return Err(why.clone()) }
        if !binding.is_empty() && self.lips_speaker().is_none() {
            return Err("Choose the speaker whose facial pose frames this binding uses.".into());
        }
        let ready = self.face_take.selected().expect("checked above");
        let ticks = line.ticks();
        let recorded = ready.tracks.samples.len();
        if ticks.abs_diff(recorded) > 1 {
            return Err(format!("The line has {ticks} ticks and the face take has {recorded}. Match their lengths before using the take."));
        }
        let mut face = ready.tracks.clone();
        face.samples.resize(ticks, Sample::default());
        let mut sheet = (*line.sheet).clone();
        let word_tracks = if stretches.iter().any(|stretch| stretch.uses(SourceTrack::Words)) {
            if let Some(voice) = &ready.voice {
                sheet.words = words::fit(voice, ticks, &sheet.text)?;
            }
            if sheet.words.is_empty() {
                return Err("Enter the line's words before using a stretch from words.".into());
            }
            Some((0..ticks).map(|tick| word_track(&sheet.words, tick)).collect::<Vec<_>>())
        } else {
            None
        };
        let mut sound_tracks = ready.sound.clone();
        if let Some(sound) = sound_tracks.as_mut() { sound.resize(ticks, Track::default()); }
        let mut performance = face::blend(&face, word_tracks.as_deref(), sound_tracks.as_deref(), stretches)?;
        let facial = performance.facial(binding)?;
        let facial_bytes = facial.len();
        let head_ticks = performance.samples.len();
        performance.start = 0.0;
        sheet.capture(performance, binding.to_vec());
        self.lips_use_face(&line, sheet, (!facial.is_empty()).then(|| facial.into()))?;
        Ok(Used {
            ticks,
            facial_bytes,
            head_ticks,
            message: if binding.is_empty() {
                "This take gives the game a jaw curve. The other face controls and head turn are in the take."
            } else {
                "The package will write the jaw curve and bound facial poses. Head turn is on its own track."
            },
        })
    }
}

fn finish(capture: Capture, thumbnail: Option<Picture>) -> Result<Ready, String> {
    let first = capture.first.ok_or("The source did not return any video frames.")?;
    let calibration = capture.calibration.ok_or("Record the two seconds of calibration before speaking.")?;
    let take = capture.take;
    let start = first + Calibration::SECONDS;
    let end = take.observations.last().ok_or("The source had no video frames.")?.time + STEP;
    let voice = take.voice(start, end)?.map(|(rate, pcm)| Wave { rate, channels: 1, pcm });
    let count = ((end - start) / STEP - 1e-6).ceil() as usize;
    let (sound, cues) = if let Some(voice) = &voice {
        let (sound, cues) = sound_tracks(voice, count)?;
        (Some(sound), cues)
    } else {
        (None, Vec::new())
    };
    let tracks = face::clean(&take, &calibration, Clean { start, end, audio: &cues })?;
    Ok(Ready { id: capture.id, take, thumbnail, tracks, voice, sound })
}

fn word_track(words: &[Word], tick: usize) -> Track {
    let at = tick as f64;
    let amounts = words::shapes_at(words, at);
    let mut track = shape_track(&amounts);
    // Keep an aligned M, B or P contact fully closed at its centre even
    // when neighbouring visemes are still being blended around it.
    if words::at(words, at).and_then(|i| words.get(i)).is_some_and(|word| {
        word.pieces.iter().any(|piece| {
            piece.shape == Shape::Closed && piece.from <= at && at < piece.to
        })
    }) {
        track.set(Channel::Closed, 1.0);
    }
    track
}

fn shape_track(amounts: &Amounts) -> Track {
    let mut track = Track::default();
    track.set(Channel::Open, amounts.jaw(&Amounts::JAW) as f32);
    track.set(Channel::Wide, amounts.get(Shape::Wide) as f32);
    track.set(Channel::Pucker, amounts.get(Shape::Round) as f32);
    track.set(Channel::Closed, amounts.get(Shape::Closed) as f32);
    track.set(Channel::Teeth, amounts.get(Shape::Teeth) as f32);
    track
}

fn sound_tracks(voice: &Wave, ticks: usize) -> Result<(Vec<Track>, Vec<AudioCue>), String> {
    let heard = mouth::hear(voice, ticks, &mouth::Options::default())?;
    let mut shapes = Vec::with_capacity(ticks);
    let mut cues = Vec::with_capacity(ticks);
    for tick in 0..ticks {
        let mut track = shape_track(&heard.keys.weights_at(tick as f64));
        let closure = heard.classes.get(tick) == Some(&Class::Closure);
        if closure { track.set(Channel::Closed, 1.0); }
        cues.push(AudioCue { closure, open: Some(track.get(Channel::Open)) });
        shapes.push(track);
    }
    Ok((shapes, cues))
}
