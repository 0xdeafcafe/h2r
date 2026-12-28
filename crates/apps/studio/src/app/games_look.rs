//! **Look in a folder…** of the Games page (docs/apps/studio/design/games.md,
//! "Looking in a folder"): what a folder holds is listed first, and only what
//! is ticked goes on the list. The looking is on a worker, and a look that is
//! stopped is let go of.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use ark_install::discovery::Snapshot;
use cmd_import::{Game, Kind};
use level_sources::Mode;

use super::{App, Said, kind_words, known_as, plural};
use crate::app::content_sources::opens;
use crate::app::new_map::wake;

/// Why one that is on the list already can't be ticked.
const LISTED: &str = "It is in the list already";
const NOTHING: &str = "There are no discs and no .map files in it";

/// A folder that is being looked in.
pub(super) struct Looking {
    folder: PathBuf,
    rx: Receiver<Result<Vec<Held>, String>>,
}

/// What a folder holds, while somebody ticks what is wanted of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFound {
    pub folder: PathBuf,
    pub held: Vec<Held>,
}

/// One disc, or one folder of maps, of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub path: PathBuf,
    /// Its own name in the folder.
    pub name: String,
    /// `Halo 2, 27 levels`.
    pub what: String,
    /// Why ick can't use it, if it can't.
    off: Option<&'static str>,
    pub listed: bool,
    pub on: bool,
}

impl Held {
    /// What stands at its right.
    pub fn says(&self) -> &str {
        if self.listed { "Added already" } else { &self.what }
    }

    /// Why it can't be ticked, if it can't.
    pub fn off(&self) -> Option<&'static str> {
        if self.listed { Some(LISTED) } else { self.off }
    }
}

impl FolderFound {
    /// How many are ticked.
    pub fn count(&self) -> usize {
        self.held.iter().filter(|h| h.on).count()
    }

    /// Tick what can be ticked, or take the tick off it.
    pub fn flip(&mut self, n: usize) {
        if let Some(held) = self.held.get_mut(n).filter(|h| h.off().is_none()) {
            held.on = !held.on;
        }
    }

    /// Why nothing of it can be added, if nothing can.
    pub fn add_off(&self) -> Option<&'static str> {
        if self.count() > 0 {
            None
        } else if self.held.iter().all(|h| h.listed) {
            Some("All of it is in the list already")
        } else if self.held.iter().all(|h| h.off().is_some()) {
            Some("Nothing in it is new and can be read")
        } else {
            Some("Tick one first")
        }
    }

    /// Note which of it are on the list. One that just went on it loses its
    /// tick.
    fn mark(&mut self, listed: &BTreeSet<PathBuf>) {
        for held in &mut self.held {
            held.listed = listed.contains(&held.path);
            held.on &= !held.listed;
        }
    }
}

/// What `look` holds, each disc and folder once, by name.
fn held(look: &Snapshot) -> Result<Vec<Held>, String> {
    let mut by: BTreeMap<&Path, Vec<(&'static str, usize, Option<&'static str>)>> = BTreeMap::new();
    for found in &look.levels {
        let kind = Kind::from_slug(found.slug);
        let name = match kind {
            Some(kind) => {
                let maps: Vec<String> = found.levels.iter().map(|l| l.stem.clone()).collect();
                kind_words(known_as(kind, &maps))
            }
            None if found.game == campaign_evolved_view::GAME => Game::CampaignEvolved.label(),
            None => continue,
        };
        let levels = found.levels.iter().filter(|l| l.mode != Mode::Shared).count();
        let off = kind.filter(|k| *k == Kind::Halo1Pc).and_then(|k| opens(k).err());
        by.entry(&found.path).or_default().push((name, levels, off));
    }
    if by.is_empty() {
        // One file that could not be read says more than that there is nothing.
        return Err(look.scan.unknown.first().map_or_else(|| NOTHING.to_owned(), |u| {
            format!("{}: {}", u.path.file_name().unwrap_or(u.path.as_os_str()).to_string_lossy(), u.reason)
        }));
    }
    let mut out: Vec<Held> = by
        .into_iter()
        .map(|(path, of)| {
            let what: Vec<String> = of.iter().map(|(name, levels, _)| format!("{name}, {}", plural(*levels, "level", "levels"))).collect();
            // With two games in one folder, one that reads is enough.
            let off = of.iter().map(|(.., off)| *off).reduce(Option::and).flatten();
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
            Held { path: path.to_owned(), name, what: what.join(". "), off, listed: false, on: off.is_none() }
        })
        .collect();
    out.sort_by_key(|h| h.name.to_lowercase());
    Ok(out)
}

/// The folder a browser puts what it downloads in, if there is one here.
pub fn downloads() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join("Downloads")).filter(|folder| folder.is_dir())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Look what is in `folder`. What is found waits to be ticked
    /// ([`Self::games_found`]), and nothing is added before that.
    pub fn games_look_in(&mut self, folder: &Path) {
        (self.games.said, self.games.found, self.games.looking) = (None, None, None);
        if !folder.is_dir() {
            self.games.said = Some(Said::NoGame(folder.to_owned(), "There is no folder there".to_owned()));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let from = folder.to_owned();
        let work = move || {
            let _ = tx.send(held(&Snapshot::gather_with(&from, None, &[], &[])));
            wake();
        };
        match std::thread::Builder::new().name("studio-games-look".into()).spawn(work) {
            Ok(_) => self.games.looking = Some(Looking { folder: folder.to_owned(), rx }),
            Err(e) => self.games.said = Some(Said::Refused(format!("The folder could not be looked in: {e}"))),
        }
    }

    /// The folder that is looked in now.
    pub fn games_looking(&self) -> Option<&Path> {
        self.games.looking.as_ref().map(|l| l.folder.as_path())
    }

    /// What the folder looked in last holds, until it is added or put away.
    pub fn games_found(&mut self) -> Option<&mut FolderFound> {
        self.games.found.as_mut()
    }

    /// Stop looking, or put away what was found.
    pub fn games_look_stop(&mut self) {
        (self.games.looking, self.games.found) = (None, None);
    }

    /// Put what is ticked on the list.
    pub fn games_add_found(&mut self) -> Result<(), String> {
        let found = self.games.found.as_ref().ok_or("No folder was looked in")?;
        if let Some(why) = found.add_off() {
            return Err(why.to_owned());
        }
        let paths = |on: bool| found.held.iter().filter(|h| h.on == on && !h.listed).map(|h| h.path.clone()).collect::<Vec<_>>();
        let (places, left) = (paths(true), paths(false));
        self.games.found = None;
        self.games_take_in(places, &left);
        Ok(())
    }

    /// Take what the look found, and keep what it says of the list true.
    pub(in crate::app) fn poll_games_look(&mut self) {
        if let Some(looking) = &self.games.looking {
            let came = match looking.rx.try_recv() {
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("ick stopped looking in it".to_owned())),
                Ok(came) => Some(came),
            };
            if let Some(came) = came {
                let folder = looking.folder.clone();
                self.games.looking = None;
                match came {
                    Ok(held) => self.games.found = Some(FolderFound { folder, held }),
                    Err(why) => self.games.said = Some(Said::NoGame(folder, why)),
                }
            }
        }
        if self.games.found.is_none() {
            return;
        }
        let listed: BTreeSet<PathBuf> = self.content().map_or_else(BTreeSet::new, |look| {
            look.scan.sources.iter().map(|s| s.path.clone()).chain(look.levels.iter().map(|f| f.path.clone())).collect()
        });
        if let Some(found) = &mut self.games.found {
            found.mark(&listed);
        }
    }

    /// Wait for the look in the folder to end (tests).
    #[cfg(test)]
    pub(crate) fn wait_games_look(&mut self) {
        let Some(looking) = self.games.looking.take() else { return };
        let came = looking.rx.recv().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(came).unwrap();
        self.games.looking = Some(Looking { folder: looking.folder, rx });
        self.poll_games_look();
    }
}

#[cfg(test)]
#[path = "games_look_tests.rs"]
mod tests;
