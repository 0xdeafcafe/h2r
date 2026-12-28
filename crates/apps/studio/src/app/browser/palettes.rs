//! The palettes a level is filled from (docs/apps/studio-web/web-editor.md,
//! "What every map has"), by the native build's names (`app/palettes.rs`).
//! The page's host reads the open disc a map at a time in a worker, keeps each
//! map's part in the browser and hands in the catalogue. With it, one person's
//! favourites and last placed ([`level_palettes::Shelf`]), which are kept with
//! their work.

use std::sync::Arc;

use ::tags::repo::TagKey;
use ::workspace::edits::key_text;
use level_palettes::{Catalogue, Shelf};

use super::App;
use super::graph::Address;
use super::kept::Kept;
use crate::web::start::Ask;

const SHELF: &str = "palette-shelf.json";

/// How far a read of the disc is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Progress {
    pub(crate) done: usize,
    /// 0 until the disc's maps are counted.
    pub(crate) of: usize,
    /// The map that is read.
    pub(crate) map: String,
}

impl Progress {
    /// Why there is nothing to look in yet.
    pub(crate) fn said(&self) -> String {
        match self.of {
            0 => "the disc is being read for the palettes: ask again in a little".into(),
            of => format!("the disc is being read for the palettes, {} of {of} done: ask again in a little", self.done),
        }
    }
}

pub(crate) struct Palettes {
    /// The disc this is of, by [`crate::web::start::Start::discs`].
    of: u32,
    read: Option<Arc<Catalogue>>,
    reading: Option<Progress>,
    /// Why the last read of the disc came to nothing, until it is told.
    failed: Option<String>,
    shelf: Kept<Shelf>,
}

impl Default for Palettes {
    fn default() -> Self {
        Self { of: 0, read: None, reading: None, failed: None, shelf: Kept::named(SHELF) }
    }
}

impl Palettes {
    /// The catalogue as last read.
    pub(crate) fn known(&self) -> Option<&Catalogue> {
        self.read.as_deref()
    }

    /// [`Self::known`], to keep while the app is changed.
    pub(crate) fn held(&self) -> Option<Arc<Catalogue>> {
        self.read.clone()
    }

    pub(crate) fn shelf(&self) -> &Shelf {
        self.shelf.now()
    }

    /// How far the disc is read, while it is.
    pub(crate) fn progress(&self) -> Option<Progress> {
        self.reading.clone()
    }
}

impl App {
    /// The catalogue, and how far the disc is read while it is being read.
    /// With no catalogue the first call starts the read; a read that came to
    /// nothing is told once, and the next call tries again.
    pub(crate) fn palettes_stand(&mut self) -> Result<(Option<Arc<Catalogue>>, Option<Progress>), String> {
        let catalogue = self.palettes_now()?;
        if catalogue.is_none() && self.palettes.reading.is_none() {
            if let Some(why) = self.palettes.failed.take() {
                return Err(why);
            }
            self.palettes_read(false)?;
        }
        Ok((catalogue, self.palettes.progress()))
    }

    /// The catalogue of the open disc, if there is one. The first call for a
    /// disc asks the browser for the one it kept.
    pub(crate) fn palettes_now(&mut self) -> Result<Option<Arc<Catalogue>>, String> {
        if self.start.disc.is_some() && self.palettes.of != self.start.discs {
            (self.palettes.of, self.palettes.read) = (self.start.discs, None);
            (self.palettes.reading, self.palettes.failed) = (None, None);
            self.start.ask(Ask::Palettes("kept"));
        }
        Ok(self.palettes.held())
    }

    /// Reads the maps of the disc whose part this browser does not have.
    /// `again`: every one of them.
    pub(crate) fn palettes_read(&mut self, again: bool) -> Result<(), String> {
        if self.palettes.reading.is_some() {
            return Ok(());
        }
        let disc = self.start.disc.as_ref().ok_or("the palettes are read off a Halo 2 disc: open one, or its maps folder")?;
        if !disc.maps.iter().any(|m| m.file().eq_ignore_ascii_case("shared.map")) {
            return Err("the palettes are read off a whole Halo 2 disc: this has some of its maps".into());
        }
        (self.palettes.of, self.palettes.failed) = (self.start.discs, None);
        self.palettes.reading = Some(Progress::default());
        self.start.ask(Ask::Palettes(if again { "again" } else { "read" }));
        Ok(())
    }

    /// Stops the read. The browser keeps the maps it is through with.
    pub(crate) fn palettes_stop(&mut self) {
        if self.palettes.reading.take().is_some() {
            self.start.ask(Ask::StopPalettes);
        }
    }

    /// The map `map` is read next, after `done` of `of`.
    pub(crate) fn palettes_reading(&mut self, map: String, done: usize, of: usize) {
        self.palettes.reading = Some(Progress { done, of, map });
    }

    /// The read came to this: the catalogue as JSON and what did not decode,
    /// or why there is none. `unkept` is why the browser does not have it for
    /// the next visit.
    pub(crate) fn palettes_came(&mut self, got: Result<(Vec<u8>, Vec<String>), String>, unkept: Option<String>) {
        self.palettes.reading = None;
        let got = got.and_then(|(bytes, problems)| match serde_json::from_slice::<Catalogue>(&bytes) {
            Ok(catalogue) => Ok((catalogue, problems)),
            Err(why) => Err(format!("what was read does not decode: {why}")),
        });
        match got {
            Ok((catalogue, problems)) => {
                self.palettes.read = Some(Arc::new(catalogue));
                for problem in problems {
                    self.info(format!("not in the palettes: {problem}"));
                }
            }
            Err(why) => {
                let why = format!("the disc was not read for the palettes: {why}");
                self.error(why.clone());
                self.palettes.failed = Some(why);
            }
        }
        if let Some(why) = unkept {
            self.info(format!("This browser does not keep the palettes for the next visit: {why}"));
        }
    }

    /// The maps of the disc that hold `key`: by the palettes, else by the lists
    /// of every map's tags. None while neither is read.
    pub(super) fn maps_with(&self, key: &TagKey) -> Vec<String> {
        let entry = self.palettes.known().and_then(|c| c.get(&format!("tag:{}", key_text(key))));
        entry.map_or_else(|| self.levels_with(&Address::tag(key)), |e| e.maps.clone())
    }

    /// Why the open level takes no tag of another map, if it takes none: a
    /// page builds packages on the disc's own levels.
    pub(super) fn takes_nothing(&self) -> Option<&'static str> {
        if self.opened_package().is_some() {
            return Some("A map made here has only what its own disc map has, and rocks: a page builds other maps' things into the disc's levels alone");
        }
        let converted = self.loaded_map().is_some_and(|open| self.start.others.maps().iter().any(|m| m.name == open));
        converted.then_some("This level is converted from another game, and packages are built on Halo 2's own levels")
    }

    /// Keep `id` as a favourite, or take it away.
    pub(crate) fn palette_favour(&mut self, id: &str, on: bool) -> Result<String, String> {
        let id = if on {
            let (catalogue, reading) = self.palettes_stand()?;
            let catalogue = catalogue.ok_or_else(|| reading.unwrap_or_default().said())?;
            catalogue.get(id).ok_or_else(|| format!("no {id} in the palettes"))?.id()
        } else {
            id.to_owned()
        };
        let kept = self.palettes.shelf.change(|shelf| shelf.favour(&id, on));
        kept.map_err(|e| format!("the favourites were not written: {e}"))?;
        Ok(id)
    }

    /// `tags` (`<group>:<path>`, or a level's rock by its id) were placed. A
    /// list that cannot be written is an error in the log: what was placed
    /// stands.
    pub(super) fn palette_placed(&mut self, tags: &[String]) {
        if tags.is_empty() {
            return;
        }
        let id = |tag: &String| if tag.starts_with("level:") { tag.clone() } else { format!("tag:{tag}") };
        let ids: Vec<String> = tags.iter().map(id).collect();
        if let Err(e) = self.palettes.shelf.change(|shelf| shelf.placed(ids.iter().map(String::as_str))) {
            self.error(format!("the last placed things were not written: {e}"));
        }
    }
}
