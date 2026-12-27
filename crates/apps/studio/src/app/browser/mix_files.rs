//! What only the browser does with a sound's files: a WAV or a FLAC comes from
//! the page's picker or a drop, and the finished sound goes to the visitor as a
//! download. Its document is saved as natively (`app/mixes/save.rs`). What is
//! open stays while maps come and go.

use std::path::Path;

use sound_edit::Wave;
use sound_edit::mixdown::mixdown_of;

use super::super::App;
use super::super::shell::{Doc, Page};
use super::super::slug::slug_of;
use super::open::stem;
use crate::web::start::Ask;

impl App {
    /// The sound in front, by its tab.
    pub(crate) fn front_sound(&self) -> Option<u64> {
        match self.front_page() {
            Page::Doc(Doc::Sound(id)) => Some(id),
            _ => None,
        }
    }

    /// Asks the page for a sound's file: to put into a sound, on a track of
    /// it at a time, or to open as one of its own.
    pub(crate) fn pick_sound(&mut self, into: Option<(u64, Option<u64>, u64)>) {
        self.sound_for = None;
        self.mixes.into = into;
        self.start.ask(Ask::Sound);
    }

    /// The file the picker was asked for. Of several, each after the first
    /// goes on a track of its own.
    pub(crate) fn sound_came(&mut self, name: &str, bytes: &[u8]) {
        if self.level_sound_came(name, bytes) {
            return;
        }
        let into = self.mixes.into;
        self.mixes.into = into.map(|(id, _, at)| (id, None, at));
        self.take_in(name, bytes, into);
    }

    /// A file dropped on the window: into the sound in front, on a track of
    /// its own where it plays from.
    pub(crate) fn sound_dropped(&mut self, name: &str, bytes: &[u8]) {
        let into = self.front_sound().map(|id| (id, None, self.mix_head(id)));
        self.take_in(name, bytes, into);
    }

    fn take_in(&mut self, name: &str, bytes: &[u8], into: Option<(u64, Option<u64>, u64)>) {
        let into = into.filter(|&(id, ..)| self.mixes.get(id).is_ok());
        let done = Wave::import(bytes).and_then(|wave| {
            let called = stem(Path::new(name));
            match into {
                Some((id, track, at)) => self.mixes.get_mut(id)?.bring(&called, wave, track, at),
                None => {
                    let id = self.mix_of(&called, wave, &[], None)?;
                    self.show_mix(id);
                    Ok(())
                }
            }
        });
        if let Err(why) = done {
            self.error(format!("{name}: {why}"));
        }
    }

    /// A step of sound `id`'s own edits.
    pub(in crate::app) fn step_sound(&mut self, id: u64, undo: bool) {
        let done = self.mixes.get_mut(id).ok().and_then(|m| m.undo_redo(undo));
        self.mix_follow(id);
        if done.is_none() {
            self.edit_nothing(undo);
        }
    }

    /// Gives the visitor sound `id`, finished, as a WAV. One that loops is
    /// three, as the game's looping sounds are. Its tracks are not in it, so
    /// it counts as no save. Answers what to say of it.
    pub fn mix_download(&mut self, id: u64) -> Result<String, String> {
        self.mix_finish(id)?;
        let mix = self.mixes.get_mut(id)?;
        if mix.end() == 0 {
            return Err("there is no sound in it yet".to_owned());
        }
        let name = slug_of(&mix.title());
        let cut = |n: usize| match n {
            0 => String::new(),
            n => format!(". {n} samples were too loud and were cut to fit"),
        };
        if mix.project().target.as_ref().is_some_and(|t| t.looping.is_some()) {
            let parts = mix.parts().ok_or("no part of it is marked to go round: Shift and a drag on the ruler marks it")?;
            for (part, wave) in [("start", parts.start.as_ref()), ("loop", Some(&parts.body)), ("end", parts.end.as_ref())] {
                if let Some(wave) = wave {
                    self.start.ask(Ask::Download { name: format!("{name}-{part}.wav"), bytes: wave.to_wav() });
                }
            }
            return Ok(format!("Your browser downloads {name}-loop.wav, its start and its end{}", cut(parts.clipped)));
        }
        let made = {
            // A copy, so what plays goes on.
            let mixer = mix.mixer().map(|m| m.clone()).ok_or("its sounds are still being read")?;
            mixdown_of(&mixer, None, &mix.output())?
        };
        self.start.ask(Ask::Download { name: format!("{name}.wav"), bytes: made.wave.to_wav() });
        Ok(format!("Your browser downloads {name}.wav{}", cut(made.clipped)))
    }
}
