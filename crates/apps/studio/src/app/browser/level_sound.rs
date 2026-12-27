//! A sound's file for a sound of the level, in the browser: the page's picker
//! hands it over, where the native window asks for its path.

use std::path::Path;

use map::TagId;

use super::App;
use super::lips::Act;
use crate::web::start::Ask;

/// What the file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SoundFor {
    /// The mouth of the line on the Lips screen is drawn from it.
    Mouth,
    /// It takes the place of a take.
    Take { range: usize, permutation: usize },
}

impl App {
    /// Asks the page for a sound's file, for sound `id` of the level.
    pub(crate) fn pick_level_sound(&mut self, id: TagId, what: SoundFor) {
        self.mixes.into = None;
        self.sound_for = Some((self.sound_key(id), what));
        self.start.ask(Ask::Sound);
    }

    /// The file the picker was asked for. Whether a sound of the level had
    /// asked, and the level is still open.
    pub(super) fn level_sound_came(&mut self, name: &str, bytes: &[u8]) -> bool {
        let asked = self.sound_for.take().filter(|(key, _)| *key == self.sound_key(key.1));
        let Some(((_, id), what)) = asked else { return false };
        let done = self.picked_file(name, bytes).and_then(|path| self.take_level_sound(id, what, &path));
        match done {
            Ok(said) => self.info(said),
            Err(why) => self.error(format!("{name}: {why}")),
        }
        true
    }

    fn take_level_sound(&mut self, id: TagId, what: SoundFor, path: &Path) -> Result<String, String> {
        match what {
            SoundFor::Mouth if self.lips_sound() != Some(id) => Err("another line is shown by now".to_owned()),
            SoundFor::Mouth => self.lips_act(&Act::FromSound { file: Some(path.to_owned()), line: None }),
            SoundFor::Take { range, permutation } => self.sound_replace(id, range, permutation, path, 0.0, None, None).map(|r| r.said()),
        }
    }
}
