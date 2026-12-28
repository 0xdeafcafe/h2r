//! Deleting converted levels and having them back (docs/apps/studio/design/games.md,
//! "Deleting converted levels").
//!
//! A deleted level goes off every list at once, and its files stay until
//! their room is needed ([`LOW`], [`FULL`]) or somebody frees it: until then
//! it comes back whole. What goes with it, and what stays because something
//! else needs it, is `ark_install::away`'s to say. Everything but the lists
//! is a worker's, one thing at a time.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ark_install::{away, disk_room};
use h1_store::Weights;
use h1_store::key::Game as StoreGame;

use super::App;

use super::films::size_line;
use super::frame::plural;
use super::games::{Level, LevelState, Row, Said};
use super::imports::GameRead;
use super::new_map::wake;

/// With less than this free a conversion makes room first, and what is
/// deleted goes for good.
const LOW: u64 = 20 << 30;
/// With less than this free room is made whether anything converts or not.
const FULL: u64 = 5 << 30;
/// How often the disk is looked at while deleted levels are on it.
const LOOK: Duration = Duration::from_secs(30);

const MOVING: &str = "The converted levels are being moved. That comes first";

/// How much room some levels take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Takes(u64),
    /// It is being worked out.
    Working,
    /// It can't be told now.
    Unknown,
}

/// What each level of a game takes, as of a revision of its store.
struct Weighed {
    game: StoreGame,
    revision: Option<String>,
    /// None when it could not be worked out.
    weights: Option<Weights>,
    known: HashMap<Vec<String>, u64>,
}

enum Done {
    Weighed(Result<Weights, String>),
    Freed(Result<u64, String>),
    Listed(Result<(), String>),
}

struct Work {
    game: StoreGame,
    /// The levels whose files go; none for the other work.
    levels: Vec<String>,
    revision: Option<String>,
    rx: Receiver<Done>,
}

#[derive(Default)]
pub struct Away {
    /// The levels that were deleted last, which Undo has back.
    last: Option<(StoreGame, Vec<String>)>,
    weighed: Vec<Weighed>,
    /// Asked for since the last look: weighed when nothing else is to do.
    weigh: Option<(StoreGame, Option<String>)>,
    free: Option<(StoreGame, Vec<String>)>,
    /// The game's own list of levels is to be made again.
    relist: bool,
    work: Option<Work>,
    looked: Option<Instant>,
    /// Making room went wrong, so it is not tried again by itself.
    stuck: bool,
    /// The room on the disk, instead of the disk's own (tests).
    pub(crate) disk: Option<u64>,
}

/// The levels of `read` that were deleted and can come back.
fn held(read: &GameRead) -> Vec<String> {
    read.deleted.iter().filter(|(_, was)| was.is_some()).map(|(stem, _)| stem.clone()).collect()
}

impl Row {
    /// Its levels are ones that can be deleted.
    pub fn deletes(&self) -> bool {
        self.store.is_some_and(away::deletes)
    }

    /// The levels of it that were deleted and can come back.
    pub fn held(&self) -> impl Iterator<Item = &Level> {
        self.levels.iter().filter(|l| l.state == LevelState::Deleted { held: true })
    }

    /// `Blood Gulch`, or `3 levels`: what of it can come back.
    pub fn held_words(&self) -> String {
        match self.held().collect::<Vec<_>>()[..] {
            [one] => one.title.clone(),
            ref some => plural(some.len(), "level", "levels"),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Why no level of `row` can be deleted now, if none can.
    pub fn games_delete_off(&self, row: &Row) -> Option<&'static str> {
        let Some(game) = row.store.filter(|_| row.deletes()) else {
            return Some("Its levels are not files ick made one by one");
        };
        if self.games_makes(game) {
            return Some("Levels of it are being converted, or are about to be");
        }
        if self.games_freeing() {
            return Some("ick is making room now");
        }
        if self.games_moving() {
            return Some(MOVING);
        }
        (row.open() == 0).then_some("None of its levels is converted")
    }

    /// The level that is open in the World is the level `stem` of `game`.
    pub fn games_level_shown(&self, game: StoreGame, stem: &str) -> bool {
        self.store_loaded.as_deref() == Some(game.map_name(stem).as_str())
    }

    /// The disk has so little room that what is deleted now is gone for
    /// good: how much there is.
    pub fn games_low_room(&self) -> Option<u64> {
        self.games_disk().filter(|free| *free < LOW)
    }

    fn games_disk(&self) -> Option<u64> {
        self.games.away.disk.or_else(|| disk_room::free(&::content::store::tags_root(&self.data_root())))
    }

    /// Delete the levels `stems` of the row `id`. They can come back until
    /// their room is needed, which with `for_good` is now.
    pub fn games_delete(&mut self, id: &str, stems: &[String], for_good: bool) -> Result<(), String> {
        let rows = self.games_rows();
        let row = rows.iter().find(|r| r.id == id).ok_or("It is not in the list any more")?;
        if let Some(why) = self.games_delete_off(row) {
            return Err(format!("{why}, so nothing was deleted"));
        }
        let game = row.store.ok_or("It has no converted levels")?;
        let mut levels = Vec::new();
        for stem in stems {
            let level = row.level(stem).filter(|l| l.state.opens()).ok_or_else(|| format!("{stem} is not converted, so there is nothing to delete"))?;
            if self.games_level_shown(game, &level.stem) {
                return Err(format!("{} is open. Open another level, then delete it", level.title));
            }
            levels.push(level.stem.clone());
        }
        if levels.is_empty() {
            return Err("No level was picked".to_owned());
        }
        away::hide(&self.data_root(), game, &levels)?;
        let away = &mut self.games.away;
        (away.relist, away.stuck) = (true, false);
        if for_good {
            away.free = Some((game, levels));
        } else {
            away.last = Some((game, levels));
        }
        self.games_away_changed();
        Ok(())
    }

    /// Have back the levels `stems` of `game`, as they were.
    pub fn games_undelete(&mut self, game: StoreGame, stems: &[String]) -> Result<(), String> {
        if self.games_freeing() {
            return Err("ick is making room now, and it can't stop part way".to_owned());
        }
        if self.games_moving() {
            return Err(MOVING.to_owned());
        }
        away::undo(&self.data_root(), game, stems)?;
        self.games.away.relist = true;
        self.games_away_changed();
        Ok(())
    }

    /// Have back what was deleted last of the row `id`, else all of it that
    /// there still is.
    pub fn games_undo_delete(&mut self, id: &str) -> Result<(), String> {
        let rows = self.games_rows();
        let row = rows.iter().find(|r| r.id == id).ok_or("It is not in the list any more")?;
        let game = row.store.ok_or("It has no converted levels")?;
        let there: Vec<String> = row.held().map(|l| l.stem.clone()).collect();
        let last = self.games.away.last.take().filter(|(g, _)| *g == game).map(|(_, levels)| levels).unwrap_or_default();
        let last: Vec<String> = there.iter().filter(|l| last.contains(l)).cloned().collect();
        let back = if last.is_empty() { there } else { last };
        if back.is_empty() {
            return Err("The files of the deleted levels are gone. Convert them again to have them back".to_owned());
        }
        self.games_undelete(game, &back)
    }

    /// Remove the files of the deleted levels of the row `id` now.
    pub fn games_free_room(&mut self, id: &str) -> Result<(), String> {
        let rows = self.games_rows();
        let row = rows.iter().find(|r| r.id == id).ok_or("It is not in the list any more")?;
        let levels: Vec<String> = row.held().map(|l| l.stem.clone()).collect();
        let Some(game) = row.store.filter(|_| !levels.is_empty()) else {
            return Err("There is nothing left to remove".to_owned());
        };
        if let Some(why) = self.games_free_off() {
            return Err(why.to_owned());
        }
        self.games.away.free = Some((game, levels));
        self.poll_games_away();
        Ok(())
    }

    /// Why no room can be made now, if it can't.
    pub fn games_free_off(&self) -> Option<&'static str> {
        if self.content_progress().is_some() {
            return Some("A game is being converted. Room is made once that is done");
        }
        if self.games_moving() {
            return Some(MOVING);
        }
        self.games_freeing().then_some("ick is making room now")
    }

    /// Files of deleted levels are being removed.
    pub fn games_freeing(&self) -> bool {
        let away = &self.games.away;
        away.free.is_some() || away.work.as_ref().is_some_and(|w| !w.levels.is_empty())
    }

    /// Whether levels of `game` are converted now, or wait for it.
    fn games_makes(&self, game: StoreGame) -> bool {
        let of = |id: &str| self.content_source(id).ok().and_then(|s| super::imports::store_game(s.kind.game())) == Some(game);
        self.content_progress().is_some_and(|p| of(&p.source)) || self.games_waiting().any(of)
    }

    /// The room that comes free when `stems` of `game` go and the rest stay.
    pub fn games_room(&mut self, game: StoreGame, stems: &[String]) -> Room {
        let read = self.imports_read(false);
        let revision = read.iter().find(|r| r.game == Some(game)).and_then(|r| r.revision.clone());
        let converts = self.content_progress().is_some();
        let away = &mut self.games.away;
        let Some(of) = away.weighed.iter_mut().find(|w| w.game == game && w.revision == revision) else {
            if converts {
                return Room::Unknown;
            }
            away.weigh = Some((game, revision));
            return Room::Working;
        };
        let Some(weights) = &of.weights else { return Room::Unknown };
        let mut stems = stems.to_vec();
        stems.sort();
        let bytes = *of.known.entry(stems).or_insert_with_key(|stems| weights.going(&stems.iter().cloned().collect::<BTreeSet<_>>()).bytes);
        Room::Takes(bytes)
    }

    fn games_away_changed(&mut self) {
        self.imports_forget();
        self.games_moved_on();
    }

    /// Make room before something is converted. Whether that is under way,
    /// so that the conversion waits.
    pub(super) fn games_room_first(&mut self) -> bool {
        if self.games_low_room().is_some() {
            self.games_make_room();
        }
        self.games_freeing()
    }

    /// The files of every deleted level of one game go, if there are any.
    fn games_make_room(&mut self) {
        if self.games_freeing() || self.games.away.stuck {
            return;
        }
        let read = self.imports_read(false);
        let some = read.iter().filter_map(|r| Some((r.game?, held(r)))).find(|(game, levels)| away::deletes(*game) && !levels.is_empty());
        self.games.away.free = some;
    }

    /// Look at the disk now and then, take what the worker has done and give
    /// it the next thing to do.
    pub(super) fn poll_games_away(&mut self) {
        if self.games.away.looked.is_none_or(|at| at.elapsed() >= LOOK) {
            self.games.away.looked = Some(Instant::now());
            if self.content_progress().is_none() && !self.games_moving() && self.games_disk().is_some_and(|free| free < FULL) {
                self.games_make_room();
            }
        }
        if let Some(work) = &self.games.away.work {
            let came = match work.rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
                Ok(done) => Some(done),
            };
            if let Some(work) = self.games.away.work.take() {
                self.games_away_done(work, came);
            }
        }
        let converts = self.content_progress().is_some() || self.games_moving();
        let away = &mut self.games.away;
        let (game, levels, revision) = if let Some((game, levels)) = away.free.take_if(|_| !converts) {
            // The list is made again with it.
            away.relist = false;
            (game, levels, None)
        } else if std::mem::take(&mut away.relist) {
            (StoreGame::Halo1, Vec::new(), None)
        } else if let Some((game, revision)) = away.weigh.take_if(|_| !converts) {
            return self.games_away_start(game, Vec::new(), revision, move |data| Done::Weighed(away::weigh(&data, game)));
        } else {
            return;
        };
        if levels.is_empty() {
            return self.games_away_start(game, levels, revision, |data| Done::Listed(away::relist(&data)));
        }
        let go: BTreeSet<String> = levels.iter().cloned().collect();
        self.games_away_start(game, levels, revision, move |data| Done::Freed(away::free(&data, game, &go)));
    }

    fn games_away_start(&mut self, game: StoreGame, levels: Vec<String>, revision: Option<String>, work: impl FnOnce(PathBuf) -> Done + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let data = self.data_root();
        let work = move || {
            let _ = tx.send(work(data));
            wake();
        };
        match std::thread::Builder::new().name("studio-deleted-levels".into()).spawn(work) {
            Ok(_) => self.games.away.work = Some(Work { game, levels, revision, rx }),
            Err(why) => self.error(format!("The converted levels could not be looked at: {why}")),
        }
    }

    fn games_away_done(&mut self, work: Work, came: Option<Done>) {
        match came {
            Some(Done::Weighed(weights)) => {
                let weights = weights.map_err(|why| self.log_only(format!("the room converted levels take: {why}"))).ok();
                let away = &mut self.games.away;
                away.weighed.retain(|w| w.game != work.game);
                away.weighed.push(Weighed { game: work.game, revision: work.revision, weights, known: HashMap::new() });
            }
            Some(Done::Freed(Ok(bytes))) => {
                self.info(format!("The files of {} were removed. {} came free", plural(work.levels.len(), "deleted level", "deleted levels"), size_line(bytes)));
                self.games_away_changed();
            }
            Some(Done::Listed(Ok(()))) => {}
            Some(Done::Listed(Err(why))) => self.error(format!("The game's list of levels could not be made again: {why}. It is made when the game starts")),
            Some(Done::Freed(Err(why))) => self.games_away_stuck(&why),
            None if !work.levels.is_empty() => self.games_away_stuck("ick stopped part way"),
            None => {}
        }
    }

    fn games_away_stuck(&mut self, why: &str) {
        self.games.away.stuck = true;
        self.games.said = Some(Said::Refused(format!("Not all files of the deleted levels could be removed: {why}. The rest go the next time")));
        self.games_away_changed();
    }

    /// Let the worker end all there is to do (tests).
    #[cfg(test)]
    pub(crate) fn wait_games_away(&mut self) {
        self.poll_games_away();
        while let Some(work) = self.games.away.work.take() {
            let came = work.rx.recv().ok();
            self.games_away_done(work, came);
            self.poll_games_away();
        }
    }
}

#[cfg(test)]
#[path = "games_away_tests.rs"]
mod tests;
