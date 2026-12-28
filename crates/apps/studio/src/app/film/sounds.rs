//! The sounds of a film, decoded on a worker and kept while ick is open:
//! those of the game by their path, and the person's own recordings, which
//! are in the film. The page plays them and a video has them through
//! [`clips`], so both sound the same.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc::{self, Receiver, Sender};

use short_film::{AudioSource, Bus, Film, sound_plan};

use crate::app::App;
#[cfg(not(feature = "native"))]
use crate::app::art_reads::is_reading;
use crate::app::audition::Clip;
use crate::app::film_render::{AudioClip, AudioKind, Stereo, Stop, recording_pcm};
#[cfg(feature = "native")]
use crate::app::tag_browse::Locator;
#[cfg(feature = "native")]
use crate::app::voices::MapLines;
#[cfg(feature = "native")]
use crate::voice::dataset::{DialogueSound, LineSource};

pub(super) const RATE: u32 = 48_000;
/// How many bars a sound's loudness is drawn with.
const BARS: usize = 240;
/// A cut in a sound is this soft, in seconds, so it does not click.
const SOFT: f64 = 0.005;

/// A sound that is decoded.
#[derive(Debug)]
pub struct Heard {
    pub samples: Arc<[Stereo]>,
    /// Its loudness from its start to its end, 0 to 1.
    pub wave: Arc<[f32]>,
}

impl Heard {
    fn new(samples: Vec<Stereo>) -> Self {
        let each = samples.len().div_ceil(BARS).max(1);
        let loud: Vec<f32> = samples.chunks(each).map(|some| some.iter().flatten().fold(0.0, |top: f32, v| top.max(v.abs()))).collect();
        let top = loud.iter().copied().fold(1e-4, f32::max);
        Self { samples: samples.into(), wave: loud.into_iter().map(|v| v / top).collect() }
    }

    fn of(clip: &Clip) -> Self {
        Self::new(clip.stereo(RATE).chunks_exact(2).map(|s| [s[0], s[1]]).collect())
    }

    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(RATE)
    }
}

/// What the game calls a sound: its path, and which of its ways of saying
/// it.
type Key = (String, usize, usize);

enum State {
    #[cfg(feature = "native")]
    Asked,
    Ready(Arc<Heard>),
    Not(String),
}

#[cfg(feature = "native")]
struct Ask {
    key: Key,
    map: String,
    tag: u32,
}

#[derive(Default)]
pub struct Sounds {
    source: Option<PathBuf>,
    have: HashMap<Key, State>,
    /// The film's own recordings, by their number and how long they are.
    own: HashMap<(short_film::Id, usize), Arc<Heard>>,
    #[cfg(feature = "native")]
    line: Option<(Sender<Ask>, Receiver<(Key, Result<Heard, String>)>)>,
}

impl Sounds {
    /// A page decodes a sound in the frame that asks for it.
    #[cfg(not(feature = "native"))]
    pub(super) fn take(&mut self) {}

    #[cfg(feature = "native")]
    pub(super) fn take(&mut self) {
        let Some((_, got)) = &self.line else { return };
        while let Ok((key, heard)) = got.try_recv() {
            self.have.insert(key, heard.map_or_else(State::Not, |h| State::Ready(Arc::new(h))));
        }
    }
}

/// The worker reads one sound after another, and keeps its level open for
/// the next.
#[cfg(feature = "native")]
fn worker(at: Locator, source: Option<PathBuf>) -> std::io::Result<(Sender<Ask>, Receiver<(Key, Result<Heard, String>)>)> {
    let (ask, asked) = mpsc::channel::<Ask>();
    let (send, got) = mpsc::channel();
    std::thread::Builder::new().name("studio-film-sounds".into()).spawn(move || {
        let mut lines = MapLines::new(at, source);
        for Ask { key, map, tag } in asked {
            let sound = DialogueSound { id: tag, name: key.0.clone(), class: 0 };
            let read = if key.1 == 0 { lines.decode(&map, &sound, key.2) } else { Err("only a sound's first range of pitch is used in a film".to_owned()) };
            let heard = read.map(|d| {
                let clip = Clip { rate: d.rate, channels: d.channels, pcm: d.pcm.into() };
                Heard::of(&clip)
            });
            if send.send((key, heard)).is_err() {
                return;
            }
        }
    })?;
    Ok((ask, got))
}

/// What a source is called on a bar.
pub(crate) fn source_words(film: &Film, source: &AudioSource) -> String {
    match source {
        AudioSource::Game { sound, .. } => super::found::nice(sound),
        AudioSource::Recording { id } => film.recordings.iter().find(|r| r.id == *id).map_or_else(|| "Gone".to_owned(), |r| r.name.clone()),
    }
}

/// A film's sounds as the mixer takes them, in seconds from its first
/// picture, each cut to its bar and gone round when it is.
pub(super) fn clips(film: &Film, heard: impl Fn(&AudioSource) -> Result<Arc<Heard>, String>) -> Result<Vec<AudioClip>, String> {
    let plan = sound_plan(film);
    let mut out = Vec::new();
    for cue in &plan.cues {
        let heard = heard(&cue.source)?;
        if heard.samples.is_empty() {
            continue;
        }
        let frames = |seconds: f64| (seconds.max(0.0) * f64::from(RATE)).round() as usize;
        let (from, long) = (frames(cue.offset), frames(cue.span.to - cue.span.from));
        let samples: Arc<[Stereo]> = if cue.looped {
            heard.samples.iter().copied().cycle().skip(from % heard.samples.len()).take(long).collect()
        } else {
            heard.samples.iter().copied().skip(from).take(long).collect()
        };
        let kind = match cue.bus {
            Bus::Dialogue => AudioKind::Dialogue,
            Bus::Sound => AudioKind::Sound,
            Bus::Music => AudioKind::Music,
        };
        out.push(AudioClip { start: cue.span.from, samples, gain: cue.gain, fade_in: SOFT, fade_out: SOFT, kind });
    }
    Ok(out)
}

impl App {
    /// A sound of the open film, asked for the first time it is wanted. An
    /// error is why there is none; None is that it is being read.
    pub(crate) fn film_heard_of(&mut self, source: &AudioSource) -> Option<Result<Arc<Heard>, String>> {
        match source {
            AudioSource::Recording { id } => {
                let Some(take) = self.film.desk.as_ref().and_then(|d| d.film().recordings.iter().find(|r| r.id == *id)) else {
                    return Some(Err("The recording is not in the film".to_owned()));
                };
                let sounds = &mut self.film.sounds;
                let key = (*id, take.samples.len());
                if let Some(heard) = sounds.own.get(&key) {
                    return Some(Ok(heard.clone()));
                }
                Some(match recording_pcm(&take.samples, take.sample_rate, take.channels) {
                    Ok(pcm) => {
                        let heard = Arc::new(Heard::new(pcm));
                        sounds.own.insert(key, heard.clone());
                        Ok(heard)
                    }
                    Err(why) => Err(why.to_string()),
                })
            }
            AudioSource::Game { sound, range, permutation } => {
                let path = self.film_source();
                if self.film.sounds.source != path {
                    self.film.sounds = Sounds { source: path, ..Sounds::default() };
                }
                let key = (sound.clone(), *range, *permutation);
                match self.film.sounds.have.get(&key) {
                    Some(State::Ready(heard)) => return Some(Ok(heard.clone())),
                    Some(State::Not(why)) => return Some(Err(why.clone())),
                    #[cfg(feature = "native")]
                    Some(State::Asked) => return None,
                    None => {}
                }
                let found = self.film_found();
                let Some(at) = found.sound(sound) else {
                    return (!found.reading()).then(|| Err(format!("{} {}", super::found::NOT_IN, super::found::nice(sound))));
                };
                let at = at.clone();
                self.film_reads_sound(key, &at)
            }
        }
    }

    #[cfg(feature = "native")]
    fn film_reads_sound(&mut self, key: Key, at: &super::found::Sound) -> Option<Result<Arc<Heard>, String>> {
        let ask = Ask { key: key.clone(), map: at.map.clone(), tag: at.tag.0 };
        if self.film.sounds.line.is_none() {
            let from = self.source()?;
            let (locator, path) = (Locator::new(from, &from.map_names()), from.path().to_path_buf());
            match worker(locator, Some(path)) {
                Ok(line) => self.film.sounds.line = Some(line),
                Err(why) => return Some(Err(format!("Sounds cannot be read: {why}"))),
            }
        }
        let sounds = &mut self.film.sounds;
        let sent = sounds.line.as_ref().is_some_and(|(ask_for, _)| ask_for.send(ask).is_ok());
        sounds.have.insert(key, if sent { State::Asked } else { State::Not("Sounds are not read any more: open the disc again".to_owned()) });
        None
    }

    /// None while its bytes are on their way.
    #[cfg(not(feature = "native"))]
    fn film_reads_sound(&mut self, key: Key, at: &super::found::Sound) -> Option<Result<Arc<Heard>, String>> {
        let read = self.sound_clip(at.tag, key.1, key.2).map_err(|why| why.to_string());
        if read.as_ref().is_err_and(|why| is_reading(why)) {
            crate::perf::keep_drawing("a film's sound");
            return None;
        }
        let heard = read.map(|clip| Arc::new(Heard::of(&clip)));
        let state = heard.clone().map_or_else(State::Not, State::Ready);
        self.film.sounds.have.insert(key, state);
        Some(heard)
    }

    /// Every sound of the open film, or what is still missing: `Err(None)`
    /// while they are read.
    pub(super) fn film_clips(&mut self, film: &Film) -> Result<Vec<AudioClip>, Option<String>> {
        let mut have: Vec<(AudioSource, Arc<Heard>)> = Vec::new();
        let mut reading = false;
        for cue in &sound_plan(film).cues {
            match self.film_heard_of(&cue.source) {
                Some(Ok(heard)) => have.push((cue.source.clone(), heard)),
                Some(Err(why)) => return Err(Some(format!("{}: {why}", source_words(film, &cue.source)))),
                None => reading = true,
            }
        }
        if reading {
            return Err(None);
        }
        clips(film, |source| have.iter().find(|(s, _)| s == source).map(|(_, h)| h.clone()).ok_or_else(|| "A sound went missing".to_owned())).map_err(Some)
    }

    /// Hear one sound of the game.
    pub(super) fn film_listen(&mut self, path: &str) -> Result<String, String> {
        let source = AudioSource::Game { sound: path.to_owned(), range: 0, permutation: 0 };
        match self.film_heard_of(&source) {
            None => Ok(format!("Reading {}. Press it again to hear it", super::found::nice(path))),
            Some(Err(why)) => Err(why),
            Some(Ok(heard)) => self.film_plays(&heard.samples).map(|()| String::new()),
        }
    }

    pub(crate) fn film_plays(&mut self, samples: &[Stereo]) -> Result<(), String> {
        let pcm: Vec<i16> = samples.iter().flatten().map(|v| (v.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16).collect();
        self.sound_play_clip(&Clip { rate: RATE, channels: 2, pcm: pcm.into() }).map(|_| ()).map_err(|why| why.to_string())
    }

    /// The film's sound from where the playhead is, or none when it stands.
    /// Slower or faster than it is, it is quiet: the pictures are what is
    /// looked at then.
    pub(super) fn film_heard(&mut self) {
        let Some(desk) = &self.film.desk else { return };
        if !desk.playing || (desk.speed - 1.0).abs() > 1e-6 {
            if self.film.heard_from.take().is_some() {
                self.sound_stop();
            }
            return;
        }
        let film = desk.film().clone();
        let (from, long) = (desk.head - film.range.from, desk.length());
        match self.film_clips(&film) {
            Err(Some(why)) => self.film.said = Some(Err(why)),
            Err(None) => self.film.said = Some(Ok("The sounds are still being read: it plays without them this time".to_owned())),
            Ok(clips) if clips.is_empty() => {}
            Ok(clips) => {
                let count = |seconds: f64| (seconds.max(0.0) * f64::from(RATE)).round() as usize;
                let mixed = video_file::mix(count(long), &clips, &Stop::default()).map_err(|why| why.to_string());
                let played = mixed.and_then(|all| self.film_plays(&all[count(from).min(all.len())..]));
                match played {
                    Ok(()) => self.film.heard_from = Some(from),
                    Err(why) => self.film.said = Some(Err(format!("It plays without sound: {why}"))),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use short_film::{AudioCue, Span};

    #[test]
    fn a_sound_is_cut_to_its_bar_and_goes_round_when_it_is_asked_to() {
        let mut film = Film::new("x");
        film.range = Span { from: 0.0, to: 4.0 };
        let source = AudioSource::Game { sound: "a".to_owned(), range: 0, permutation: 0 };
        let cue = |id, looped| AudioCue { id, source: source.clone(), span: Span { from: 1.0, to: 3.0 }, offset: 0.5, gain: 1.0, looped };
        (film.sounds, film.music) = (vec![cue(1, false)], vec![cue(2, true)]);
        let one = Arc::new(Heard::new(vec![[0.5; 2]; RATE as usize]));
        let clips = clips(&film, |_| Ok(one.clone())).unwrap();
        let long = |kind| clips.iter().find(|c| c.kind == kind).unwrap().samples.len();
        assert_eq!((long(AudioKind::Sound), long(AudioKind::Music)), (RATE as usize / 2, RATE as usize * 2));
        assert_eq!((clips[0].start, one.wave[0]), (1.0, 1.0));
    }
}
