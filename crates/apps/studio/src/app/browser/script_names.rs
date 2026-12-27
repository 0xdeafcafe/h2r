//! What the scripts of the disc's other levels call the game's functions, in
//! the page (docs/apps/studio/design/scripts.md, "In the browser"). The native
//! build reads them all on a thread (`app/scripts/names.rs`). The page has
//! none: the Functions list asks for a little a frame while it shows
//! ([`App::read_script_names`]), a level's tables in one and their names in
//! the next, and has them all from then on. They are not kept for the next
//! visit.

use std::sync::Arc;

use h2_web::on_demand::{DiscBytes, Wait};
use h2_web::scenario::maps_path;
use hostfs::portable::File;
use hs::{Catalog, Learnt};

use crate::app::App;

/// The names the levels give, and the read of them.
#[derive(Default)]
pub struct Names {
    /// The levels they are of, as [`levels`] lists them, read or being read.
    of: Option<Vec<String>>,
    pub(super) learnt: Arc<Learnt>,
    reading: Option<Reading>,
    failed: Option<String>,
    /// Goes up with every change of the names.
    pub(crate) turn: u64,
}

struct Reading {
    bytes: DiscBytes,
    maps: Vec<String>,
    /// How many are read.
    done: usize,
    /// The place of the next while its bytes are on their way.
    wait: Wait,
    /// Its tables, once they are here.
    tables: Option<hs::Scenario>,
    learnt: Learnt,
    /// What did not read, and names that are spelt two ways.
    problems: Vec<String>,
}

/// The levels among `bytes`, in the order of their names: the same for every
/// level of one disc.
fn levels(bytes: &DiscBytes) -> Vec<String> {
    let files = bytes.files().map(|(name, _)| name.to_ascii_lowercase());
    let mut maps: Vec<String> = files.filter(|name| name.ends_with(".map")).collect();
    maps.sort();
    maps
}

fn stem(file: &str) -> &str {
    file.strip_suffix(".map").unwrap_or(file)
}

fn tables(file: &str) -> Result<hs::Scenario, String> {
    let file = File::open(maps_path(file)).map_err(|e| e.to_string())?;
    let mut map = map::Map::from_reader(file).map_err(|e| e.to_string())?;
    hs::Scenario::read(&mut map).map_err(|e| e.to_string())
}

impl Reading {
    fn new(bytes: DiscBytes, maps: Vec<String>) -> Reading {
        Reading { bytes, maps, done: 0, wait: Wait::default(), tables: None, learnt: Learnt::default(), problems: Vec::new() }
    }

    /// Reads on through `bytes`: another level of the same disc was opened.
    fn follow(&mut self, bytes: &DiscBytes) {
        if !self.bytes.is(bytes) {
            (self.bytes, self.wait) = (bytes.clone(), Wait::default());
        }
    }

    fn missed(&mut self, file: &str, why: impl std::fmt::Display) {
        self.problems.push(format!("{}: {why}", stem(file)));
        self.done += 1;
    }

    /// Does the next of it, one of the two halves of a level. Whether there is
    /// more to do.
    fn step(&mut self, catalog: &Catalog) -> bool {
        let Some(file) = self.maps.get(self.done).cloned() else { return false };
        if let Some(tables) = self.tables.take() {
            match Learnt::of(stem(&file), &tables, catalog) {
                Ok(learnt) => {
                    self.problems.extend(self.learnt.take(learnt));
                    self.done += 1;
                }
                Err(why) => self.missed(&file, why),
            }
        } else {
            let name = self.bytes.named(&file).unwrap_or(&file).to_owned();
            match self.bytes.read(&mut self.wait, || tables(&name)) {
                None => {}
                Some(Ok(Ok(tables))) => self.tables = Some(tables),
                Some(Ok(Err(why)) | Err(why)) => self.missed(&file, why),
            }
        }
        self.done < self.maps.len()
    }
}

impl Names {
    /// How far the levels are read, while they are.
    pub(crate) fn reading(&self) -> Option<String> {
        let reading = self.reading.as_ref()?;
        Some(format!("Reading names from the other maps, {} of {}", reading.done, reading.maps.len()))
    }

    /// Why there are none from other levels.
    pub(crate) fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Begins with the levels of `bytes`, unless they are read or did not
    /// read. Whether what was known goes: it was another disc's.
    fn begin(&mut self, bytes: &DiscBytes) -> bool {
        let maps = levels(bytes);
        if self.of.as_ref() == Some(&maps) {
            return false;
        }
        let had = !self.learnt.is_empty();
        *self = Names { of: Some(maps.clone()), turn: self.turn + u64::from(had), ..Names::default() };
        if maps.len() < 2 {
            self.failed = Some("Other maps name more of them: open a Halo 2 disc, or its maps folder".into());
        } else {
            self.reading = Some(Reading::new(bytes.clone(), maps));
        }
        had
    }

    /// Takes the names in, or why there are none. What did not read.
    fn end(&mut self, reading: Reading) -> Vec<String> {
        let Reading { learnt, mut problems, .. } = reading;
        if learnt.is_empty() {
            let why = if problems.is_empty() { "no map on it calls any".to_owned() } else { problems.remove(0) };
            self.failed = Some(format!("The other maps were not read for names: {why}"));
        } else {
            self.learnt = Arc::new(learnt);
            self.turn += 1;
        }
        problems
    }
}

impl App {
    /// Reads a little more of the disc's other levels for the names of
    /// functions. Called in each frame that shows the Functions list, which is
    /// when the read begins.
    pub(crate) fn read_script_names(&mut self) {
        let (Some(bytes), Some(Ok(loaded))) = (&self.start.bytes, &mut self.scripts.state) else { return };
        let names = &mut self.scripts.names;
        if names.begin(bytes) {
            loaded.learn(names.learnt.clone());
        }
        let Some(mut reading) = names.reading.take() else { return };
        reading.follow(bytes);
        if reading.step(&loaded.catalog) {
            names.reading = Some(reading);
            crate::perf::keep_drawing("names of functions");
            return;
        }
        let problems = names.end(reading);
        loaded.learn(names.learnt.clone());
        let failed = names.failed.clone();
        for problem in problems {
            self.info(format!("the names of script functions: {problem}"));
        }
        if let Some(why) = failed {
            self.error(why);
        }
    }

    /// Reads the levels again when the list next shows, after that failed.
    pub(super) fn learn_script_names_again(&mut self) {
        let names = &mut self.scripts.names;
        if names.reading.is_none() {
            (names.of, names.failed) = (None, None);
        }
    }
}

#[cfg(test)]
#[path = "script_names_tests.rs"]
mod tests;
