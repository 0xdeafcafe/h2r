//! A sound's files in the browser, by the names of the native window's
//! (`app/mixes/files.rs` and `save.rs`): a WAV or a FLAC comes from the
//! page's picker, and the finished sound goes to the visitor as a download.
//! What is open stays while maps come and go.

use std::path::{Path, PathBuf};

use sound_edit::{Target, Wave};
use sound_edit::mixdown::mixdown_of;

use super::super::App;
use super::super::shell::{Doc, Page};
use super::super::slug::slug_of;
use super::open::stem;
use crate::web::start::Ask;

/// Said of what puts a sound in a package, or reads a file by its path.
const NO_PACKAGES: &str = "Not in the browser: a sound is not put into a package here, and a file is opened through File > Open a sound";

/// What a save handed over.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    /// The file's name.
    pub name: String,
    pub duration_ms: u64,
    /// Samples that were too loud for the file, cut to fit.
    pub clipped: usize,
}

impl Saved {
    /// It in a sentence, for the log.
    pub fn line(&self) -> String {
        let loud = match self.clipped {
            0 => String::new(),
            n => format!(". {n} samples were too loud and were cut to fit"),
        };
        format!("saved {}, {:.2} s{loud}. Your browser downloads it", self.name, self.duration_ms as f64 / 1000.0)
    }
}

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

    pub fn mix_open(&mut self, _path: &Path) -> Result<u64, String> {
        Err(NO_PACKAGES.to_owned())
    }

    pub fn mix_open_item(&mut self, _package: &str, _source: &str) -> Result<u64, String> {
        Err(NO_PACKAGES.to_owned())
    }

    pub fn mix_import(&mut self, _id: u64, _file: &Path, _track: Option<u64>, _at: u64) -> Result<(), String> {
        Err(NO_PACKAGES.to_owned())
    }

    /// No package keeps the document a take was made with.
    pub(super) fn mix_saved(&self, _tag: &str, _range: usize, _permutation: usize) -> Option<PathBuf> {
        None
    }

    /// The takes the level's sound has: no package adds any.
    pub fn mix_takes(&mut self, id: u64) -> super::Takes {
        let looping = self.mixes.get(id).ok().and_then(|m| m.project().target.clone()).filter(|t| t.looping.is_some());
        if let Some(target) = looping {
            return self.level_loop_takes(&target);
        }
        let range = self.mixes.get(id).ok().and_then(|m| Some(m.project().target.as_ref()?.range));
        let own = self.mix_own(id).zip(range);
        let count = own.and_then(|(own, range)| Some(own.info.ranges.get(range)?.len()));
        super::Takes { count: count.unwrap_or(0), ..super::Takes::default() }
    }

    pub fn mix_loop_out(&mut self, _id: u64) -> Result<(), String> {
        Err(NO_PACKAGES.to_owned())
    }

    pub fn mix_take_out(&mut self, _id: u64) -> Result<(), String> {
        Err(NO_PACKAGES.to_owned())
    }

    pub(super) fn loop_saved(&self, _target: &Target) -> Option<PathBuf> {
        None
    }

    /// Hands sound `id`, finished, to the page as a WAV to download. One that
    /// loops is three, as the game's looping sounds are.
    pub fn mix_save(&mut self, id: u64, _package: Option<&str>) -> Result<Saved, String> {
        self.mix_finish(id)?;
        let mix = self.mixes.get_mut(id)?;
        if mix.end() == 0 {
            return Err("there is no sound in it yet".to_owned());
        }
        if mix.project().target.as_ref().is_some_and(|t| t.looping.is_some()) {
            let parts = mix.parts().ok_or("no part of it is marked to go round: Shift and a drag on the ruler marks it")?;
            let name = slug_of(&mix.title());
            let body = parts.body.duration_ms();
            mix.saved = mix.project().clone();
            for (part, wave) in [("start", parts.start.as_ref()), ("loop", Some(&parts.body)), ("end", parts.end.as_ref())] {
                if let Some(wave) = wave {
                    self.start.ask(Ask::Download { name: format!("{name}-{part}.wav"), bytes: wave.to_wav() });
                }
            }
            return Ok(Saved { name: format!("{name}-loop.wav, its start and its end"), duration_ms: body, clipped: parts.clipped });
        }
        let made = {
            // A copy, so what plays goes on.
            let mixer = mix.mixer().map(|m| m.clone()).ok_or("its sounds are still being read")?;
            mixdown_of(&mixer, None, &mix.output())?
        };
        mix.saved = mix.project().clone();
        let saved = Saved { name: format!("{}.wav", slug_of(&mix.title())), duration_ms: made.wave.duration_ms(), clipped: made.clipped };
        self.start.ask(Ask::Download { name: saved.name.clone(), bytes: made.wave.to_wav() });
        Ok(saved)
    }
}
