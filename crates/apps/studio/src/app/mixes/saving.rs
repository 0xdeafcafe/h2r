//! A save that waits for the game's tags. Until they are read nobody knows
//! whether a name in `sound\` is one of the game's own, so a sound that goes
//! there is taken on and saved the moment they are.
use super::super::{App, package_journal};
use super::save::{Saved, TAGS_READING};

/// A save asked for that waits.
pub(super) struct Later {
    mix: u64,
    package: Option<String>,
    /// An agent's call asked for it, and is told how it went.
    call: bool,
    done: Option<Result<Saved, String>>,
}

impl App {
    /// [`App::mix_save`], or `None` when it is saved later: once the game's
    /// tags, which are being read now, are in.
    pub fn mix_save_when_read(&mut self, id: u64, package: Option<&str>, call: bool) -> Result<Option<Saved>, String> {
        match self.mix_save(id, package) {
            Err(why) if why == TAGS_READING => {
                self.mixes.later.retain(|later| (later.mix, later.call) != (id, call));
                self.mixes.later.push(Later { mix: id, package: package.map(str::to_owned), call, done: None });
                Ok(None)
            }
            saved => saved.map(Some),
        }
    }

    /// Whether sound `id` is saved as soon as the game's tags are read.
    pub fn mix_is_saving(&self, id: u64) -> bool {
        self.mixes.later.iter().any(|later| later.mix == id && later.done.is_none())
    }

    /// How a save of sound `id` that a call asked for went, once it is known.
    pub fn mix_saved_later(&mut self, id: u64) -> Option<Result<Saved, String>> {
        let Some(at) = self.mixes.later.iter().position(|later| later.call && later.mix == id) else {
            return Some(Err("The sound was not saved: ask again".into()));
        };
        self.mixes.later[at].done.as_ref()?;
        self.mixes.later.remove(at).done
    }

    /// Do the saves that waited, once the tags are read.
    /// [`App::poll_workspace`] calls this between frames.
    pub(in crate::app) fn poll_mix_saves(&mut self) {
        if self.mixes.later.iter().all(|later| later.done.is_some()) {
            return;
        }
        if self.index_status()["state"] == "building" {
            // An idle window looks again until they are.
            crate::perf::keep_slow();
            return;
        }
        for mut later in std::mem::take(&mut self.mixes.later) {
            if later.done.is_some() {
                self.mixes.later.push(later);
                continue;
            }
            let package = later.package.clone();
            let mut save = || self.mix_save(later.mix, package.as_deref());
            let saved = if later.call { package_journal::as_by("agent", save) } else { save() };
            match saved {
                Err(why) if why == TAGS_READING => self.mixes.later.push(later),
                saved if later.call => {
                    later.done = Some(saved);
                    self.mixes.later.push(later);
                }
                Ok(saved) => self.info(saved.line()),
                Err(why) => self.error(why),
            }
        }
    }
}
