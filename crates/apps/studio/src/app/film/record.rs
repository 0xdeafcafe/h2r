//! A line said by the person at the window. The microphone is turned on with
//! a press there and nowhere else ([`ByHand`]), and goes off with the press
//! that stops it, or when another page comes to the front.

use film_desk::Edit;
use short_film::{Id, Recording};
use sound_edit::take::Take;

use crate::app::App;
use crate::app::mixes::{ByHand, Ear, open_ear};

/// The browser hands the page no microphone yet.
const NO_EAR: &str = "Not in the browser: the page turns no microphone on. Put a sound of the game on the line, or record it in the desktop editor";

/// The longest a line is recorded for, in seconds.
pub(crate) const LONGEST: f64 = 30.0;

pub struct Recorder {
    ear: Box<dyn Ear + Send>,
    take: Option<Take>,
    pub line: Id,
    pub loud: f32,
}

impl Recorder {
    pub fn seconds(&self) -> f64 {
        self.take.as_ref().map_or(0.0, |t| t.frames() as f64 / f64::from(t.rate()))
    }
}

impl App {
    /// Turn the microphone on for line `id`.
    pub(crate) fn film_record(&mut self, id: Id, _by: ByHand) -> Result<String, String> {
        let done = (|| {
            let desk = self.film.open()?;
            if !desk.film().lines.iter().any(|l| l.id == id) {
                return Err("Add a line first".to_owned());
            }
            desk.playing = false;
            self.sound_stop();
            let ear = open_ear(None).map_err(|why| if cfg!(feature = "native") { why } else { NO_EAR.to_owned() })?;
            self.film.recorder = Some(Recorder { ear, take: None, line: id, loud: 0.0 });
            Ok("Say it. Press again when you have".to_owned())
        })();
        self.film.said = Some(done.clone());
        done
    }

    /// Once a frame: what the microphone heard.
    pub(super) fn film_records(&mut self) {
        let front = self.film_in_front();
        let Some(recorder) = &mut self.film.recorder else { return };
        crate::perf::keep_drawing("recording a line");
        let heard = (|| {
            if let Some(why) = recorder.ear.lost() {
                return Err(why);
            }
            let Some(format) = recorder.ear.format() else { return Ok(()) };
            let (rate, channels) = format?;
            if recorder.take.is_none() {
                recorder.take = Some(Take::start(channels, rate)?);
            }
            let samples = recorder.ear.heard();
            if let Some(take) = &mut recorder.take {
                recorder.loud = take.append(&samples);
            }
            Ok(())
        })();
        let long = recorder.seconds();
        if let Err(why) = heard {
            self.film.recorder = None;
            self.film.said = Some(Err(why));
        } else if !front {
            self.film.recorder = None;
            self.film.said = Some(Err("The microphone is off: the film is not in front. That take was not kept".to_owned()));
        } else if long >= LONGEST {
            self.film.said = Some(self.film_stop_record());
        }
    }

    /// Stop, and the line is said with it.
    pub(crate) fn film_stop_record(&mut self) -> Result<String, String> {
        let recorder = self.film.recorder.take().ok_or("Nothing is being recorded")?;
        let take = recorder.take.filter(|t| t.frames() > 0).ok_or_else(|| host_shell::words::fixed("The microphone heard nothing. Look at which one is chosen in this Mac's Sound settings"))?;
        let wave = take.wave();
        self.film_keep_take(recorder.line, wave)
    }

    /// Line `id` is said with `wave` from now on, and has it as a take.
    pub(super) fn film_keep_take(&mut self, id: Id, wave: sound_edit::Wave) -> Result<String, String> {
        let film = self.film.open()?.film();
        let mut line = film.lines.iter().find(|l| l.id == id).cloned().ok_or("The line is not in the film any more")?;
        let name = format!("Take {}", line.takes.len() + 1);
        let recording = Recording::from_wave(film.next_id(), name.clone(), wave.clone());
        let seconds = recording.duration();
        line.span.to = line.span.from + seconds;
        // Without words to say there are no lips to move, only the sound.
        let timed = (!line.text.trim().is_empty()).then(|| line.time_speech(&wave)).transpose();
        let timed = timed.map_err(|why| format!("Its words were not found in the sound: {why}"))?.is_some();
        let edit = Edit::AddTake { id: line.id, recording, mouth: line.mouth.clone().filter(|_| timed), words: timed.then(|| line.words.clone()) };
        self.film_edit(&edit, None)?;
        Ok(format!("{name} is kept, {seconds:.1} seconds long"))
    }
}
