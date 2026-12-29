//! A line that is typed, said by a voice that was taught on this Mac. Voices
//! that would send the words anywhere are never asked.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use host_shell::words::{fixed, say};
use short_film::{Id, Person};
use sound_edit::Wave;

use crate::app::App;
use crate::voice::sidecar::Stopper;
use crate::voice::dataset::CHARACTERS;
use crate::voice::{Engine, Pcm, Request};

/// A line that is being said.
pub(crate) struct Saying {
    pub line: Id,
    rx: Receiver<Result<Pcm, String>>,
    stop: Arc<Mutex<Option<Stopper>>>,
}

/// The voice somebody has in the game, by what the disc calls them: his look
/// first, for Johnson is a look of the marine's body.
fn own_voice(person: &Person) -> Option<&'static str> {
    let voice = |name: &str| {
        let name = name.to_lowercase().replace('_', "");
        let name = if name.contains("dervish") { "arbiter" } else { name.as_str() };
        CHARACTERS.iter().map(|c| c.id).find(|id| name.contains(id))
    };
    person.variant.as_deref().and_then(voice).or_else(|| voice(person.model.rsplit('/').next()?))
}

impl App {
    /// The voices a line can be typed for: each by its id and its name.
    pub(crate) fn film_voices(&self) -> Vec<(String, String)> {
        self.voice_statuses().into_iter().filter(|v| !v.is_announcer()).map(|v| (v.id, v.name)).collect()
    }

    /// Why `voice` says no typed line, or None when it can.
    pub(super) fn film_voice_off(&self, voice: &str) -> Option<String> {
        self.voice_status(voice).is_none_or(|v| v.is_announcer()).then(|| say(&format!("There is no voice called {voice} that stays on this Mac")).into_owned())
    }

    /// The voice `person` has: the one picked for them, or their own.
    pub(crate) fn film_voice_of(&self, person: &Person) -> Option<String> {
        self.film.voices.get(&film_desk::who::of(person)).cloned().or_else(|| own_voice(person).map(str::to_owned))
    }

    /// Why line `id` cannot be said by a voice now.
    pub(crate) fn film_say_off(&self, id: Id) -> Option<String> {
        let film = self.film.desk.as_ref()?.film();
        let Some(line) = film.lines.iter().find(|l| l.id == id) else { return Some("Add a line first".to_owned()) };
        if self.film.saying.is_some() {
            return Some("A line is being said".to_owned());
        }
        if line.text.trim().is_empty() {
            return Some("Type what he says first".to_owned());
        }
        let person = film.people.iter().find(|p| p.id == line.person)?;
        let Some(voice) = self.film_voice_of(person) else { return Some(format!("Pick a voice for {} first, or record the line", person.name)) };
        let maker = self.voice_maker(Engine::Clone);
        if !maker.stays() {
            return Some(fixed("That voice would send the words away from this Mac").to_owned());
        }
        maker.standing(&voice).say.err().map(|why| format!("{why}. Until then, record the line"))
    }

    /// Say line `id`: what is said is another take of it.
    pub(super) fn film_say(&mut self, id: Id) -> Result<String, String> {
        if let Some(why) = self.film_say_off(id) {
            return Err(why);
        }
        let film = self.film.open()?.film();
        let line = film.lines.iter().find(|l| l.id == id).ok_or("Add a line first")?.clone();
        let person = film.people.iter().find(|p| p.id == line.person).ok_or("Whoever says it is not in the film")?.clone();
        let voice = self.film_voice_of(&person).ok_or("Pick a voice first")?;
        let ask = Request { text: line.text.trim().to_owned(), voice, model: None, speed: 1.0, reference: None, seed: line.takes.len() as u64 };
        let maker = self.voice_maker(Engine::Clone);
        let stop = Arc::new(Mutex::new(None));
        let (tx, rx) = channel();
        let held = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("film-say".into())
            .spawn(move || {
                let said = maker.take(&ask, &|stopper| *held.lock().unwrap_or_else(|e| e.into_inner()) = stopper);
                let _gone = tx.send(said.map_err(|why| why.readable()));
            })
            .map_err(|why| format!("It could not be started: {why}"))?;
        self.film.saying = Some(Saying { line: id, rx, stop });
        Ok("Saying it".to_owned())
    }

    pub(super) fn film_stop_saying(&mut self) {
        if let Some(saying) = self.film.saying.take()
            && let Some(stop) = saying.stop.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            stop();
        }
    }

    /// Once a frame: the line that is said.
    pub(super) fn film_says(&mut self) {
        let Some(saying) = &self.film.saying else { return };
        crate::perf::keep_drawing("a line being said");
        let line = saying.line;
        let said = match saying.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The voice stopped before it had said it".to_owned()),
            Ok(said) => said,
        };
        self.film.saying = None;
        let kept = said.and_then(|pcm| self.film_keep_take(line, Wave { rate: pcm.rate, channels: 1, pcm: pcm.samples }));
        self.film.said = Some(kept);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn somebody_has_the_voice_they_have_in_the_game() {
        let of = |model: &str, variant: Option<&str>| own_voice(&Person { model: model.to_owned(), variant: variant.map(str::to_owned), ..crate::app::film::tests::person() });
        assert_eq!(of("bipd:objects/characters/marine/marine", Some("johnson")), Some("johnson"));
        assert_eq!(of("bipd:objects/characters/marine/marine", Some("johnson_dress")), Some("johnson"));
        assert_eq!(of("bipd:objects/characters/marine/marine", None), None, "another marine has not his voice");
        assert_eq!(of("bipd:objects/characters/dervish/dervish", None), Some("arbiter"));
        assert_eq!(of("bipd:objects/characters/dervish/dervish", Some("nude")), Some("arbiter"));
        assert_eq!(of("bipd:objects/characters/grunt/grunt", None), None);
    }
}
