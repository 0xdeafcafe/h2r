//! A line that is typed, in a browser: no voice is taught there and none
//! runs there, so each way to say one says so.

use short_film::{Id, Person};

use crate::app::App;

const NONE: &str = "No voice runs in the browser. Put a sound of the game on the line, or say it in the desktop editor";

/// A line that is being said. None ever is.
pub(crate) struct Saying {
    pub line: Id,
}

impl App {
    pub(crate) fn film_voices(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    pub(super) fn film_voice_off(&self, _voice: &str) -> Option<String> {
        Some(NONE.to_owned())
    }

    pub(crate) fn film_voice_of(&self, person: &Person) -> Option<String> {
        self.film.voices.get(&film_desk::who::of(person)).cloned()
    }

    pub(crate) fn film_say_off(&self, _id: Id) -> Option<String> {
        Some(NONE.to_owned())
    }

    pub(super) fn film_say(&mut self, _id: Id) -> Result<String, String> {
        Err(NONE.to_owned())
    }

    pub(super) fn film_stop_saying(&mut self) {
        self.film.saying = None;
    }

    pub(super) fn film_says(&mut self) {}
}
