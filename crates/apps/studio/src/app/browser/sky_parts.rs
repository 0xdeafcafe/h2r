//! The levels of the disc a sky takes pieces of, in the page
//! (docs/apps/studio/design/skybox.md, "In the browser"). None is here whole:
//! what a sky needs of one is asked of the disc's worker
//! (`h2_web::on_demand`), and until it is in, the piece says that it is being
//! read. The native side of it is `starter_map::sky::with_sources`.
//!
//! Each level is read by itself, so a sky with pieces of many has never more
//! than one of them to wait for in the page's memory. What was cut of one is
//! the cutter's from then on, and the next goes without it.

use std::collections::{BTreeMap, BTreeSet};

use h2_web::on_demand::{DiscBytes, Wait};
use h2_web::scenario::maps_path;
use hostfs::portable::File;
use skybox::{Cutter, Error, Files, Held, Mesh, Picture, Sources};
use starter_map::sky::with_files;
use tags::repo::TagSource;

use super::art_reads::READING;

/// How often one call may begin again with a level more.
const TURNS: usize = 8;

/// What work on a sky is given.
type Work<'a, T> = dyn Fn(&mut Cutter, &mut dyn Sources) -> T + 'a;

pub(super) struct Parts {
    bytes: DiscBytes,
    /// The levels that are being read, by name in small letters.
    waits: BTreeMap<String, Wait>,
    /// Those that do not open, and why.
    refused: BTreeMap<String, String>,
    /// How many have come in, or were refused.
    pub landed: u64,
}

/// The sources with no level open.
struct Closed<'a> {
    own: Held<'a>,
    of: &'a Parts,
    /// The levels that were asked for and can be read.
    wanted: BTreeSet<String>,
}

/// The sources with one level open.
struct Only<'a> {
    map: &'a str,
    open: &'a mut dyn Sources,
    of: &'a Parts,
    /// Another was asked for, and can be read.
    others: bool,
    /// Why this one did not open.
    failed: Option<String>,
}

/// What became of a level that was wanted.
enum Came<T> {
    No,
    /// It is in, and what was made with it is whole or is not.
    Yes(Option<T>),
}

impl Parts {
    pub fn new(bytes: DiscBytes) -> Parts {
        Parts { bytes, waits: BTreeMap::new(), refused: BTreeMap::new(), landed: 0 }
    }

    /// The same disc is read through `bytes` from now on: another of its
    /// levels was opened.
    pub fn follow(&mut self, bytes: &DiscBytes) {
        if !self.bytes.is(bytes) {
            *self = Parts { landed: self.landed + 1, ..Parts::new(bytes.clone()) };
        }
    }

    /// Asks again for the levels that did not open.
    pub fn again(&mut self) {
        if !self.refused.is_empty() {
            self.refused.clear();
            self.landed += 1;
        }
    }

    /// Why `map` is not open, and whether it will be.
    fn shut(&self, map: &str) -> (Error, bool) {
        let why = match self.refused.get(&map.to_ascii_lowercase()) {
            Some(why) => why.clone(),
            None if self.bytes.named(&file_of(map)).is_none() => "the open disc has no such level".to_owned(),
            None => return (Error(format!("{map}: {READING}")), true),
        };
        (Error(format!("{map}: {why}")), false)
    }

    /// What `work` makes of the disc beside `own`, the open level's files. It
    /// runs more than once, and keeps nothing but what it puts in the cutter.
    /// While a level is on its way, asking for it answers [`READING`], and the
    /// same call again a frame later is how it comes.
    pub fn with<T>(&mut self, cutter: &mut Cutter, own: &Files, work: &Work<'_, T>) -> T {
        let mut turns = 0;
        loop {
            let (made, wanted) = {
                let nothing = |map: &str| Err(Error(format!("{map} is not open")));
                let mut closed = Closed { own: Held::new(own, nothing), of: self, wanted: BTreeSet::new() };
                let made = work(cutter, &mut closed);
                (made, closed.wanted)
            };
            let mut landed = false;
            for map in wanted {
                match self.read(&map, cutter, own, work) {
                    Came::No => {}
                    Came::Yes(Some(whole)) => return whole,
                    Came::Yes(None) => landed = true,
                }
            }
            turns += 1;
            if !landed || turns >= TURNS {
                return made;
            }
        }
    }

    /// Does `work` with `map` alone open, once the bytes it reads of it are
    /// here. What a run made of bytes that were not is thrown away.
    fn read<T>(&mut self, map: &str, cutter: &mut Cutter, own: &Files, work: &Work<'_, T>) -> Came<T> {
        let mut wait = self.waits.remove(map).unwrap_or_default();
        let of = &*self;
        let done = of.bytes.read(&mut wait, || {
            let mut cutter = cutter.clone();
            let open = |name: &str| {
                let file = file_of(name);
                let file = of.bytes.named(&file).ok_or("the open disc has no such level")?;
                File::open(maps_path(file)).map_err(|e| e.to_string())
            };
            let (made, others, failed) = with_files(1, own, &open, |sources| {
                let mut only = Only { map, open: sources, of, others: false, failed: None };
                let made = work(&mut cutter, &mut only);
                (made, only.others, only.failed)
            });
            (cutter, made, others, failed)
        });
        let Some(done) = done else {
            self.waits.insert(map.to_owned(), wait);
            crate::perf::keep_drawing("a sky of the disc");
            return Came::No;
        };
        self.landed += 1;
        match done {
            Ok((cut, made, others, failed)) => {
                *cutter = cut;
                if let Some(why) = failed {
                    self.refused.insert(map.to_owned(), why);
                }
                Came::Yes((!others).then_some(made))
            }
            Err(why) => {
                self.refused.insert(map.to_owned(), why);
                Came::Yes(None)
            }
        }
    }
}

fn file_of(map: &str) -> String {
    format!("{map}.map")
}

impl Sources for Closed<'_> {
    fn map(&mut self, map: &str) -> skybox::Result<&mut dyn TagSource> {
        let (why, comes) = self.of.shut(map);
        if comes {
            self.wanted.insert(map.to_ascii_lowercase());
        }
        Err(why)
    }

    fn mesh(&mut self, name: &str) -> skybox::Result<Mesh> {
        self.own.mesh(name)
    }

    fn picture(&mut self, name: &str) -> skybox::Result<Picture> {
        self.own.picture(name)
    }
}

impl Sources for Only<'_> {
    fn map(&mut self, map: &str) -> skybox::Result<&mut dyn TagSource> {
        if !map.eq_ignore_ascii_case(self.map) {
            let (why, comes) = self.of.shut(map);
            self.others |= comes;
            return Err(why);
        }
        match self.open.map(self.map) {
            Ok(open) => Ok(open),
            Err(Error(why)) => {
                let bare = why.strip_prefix(self.map).and_then(|why| why.strip_prefix(": ")).unwrap_or(&why);
                self.failed = Some(bare.to_owned());
                Err(Error(why))
            }
        }
    }

    fn mesh(&mut self, name: &str) -> skybox::Result<Mesh> {
        self.open.mesh(name)
    }

    fn picture(&mut self, name: &str) -> skybox::Result<Picture> {
        self.open.picture(name)
    }
}

#[cfg(test)]
#[path = "sky_parts_tests.rs"]
mod tests;
