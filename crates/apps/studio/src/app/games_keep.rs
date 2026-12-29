//! Keeping the converted levels in another folder (docs/apps/studio/design/games.md,
//! "Keeping converted levels elsewhere"): what the page shows of it and
//! asks for. The moving is `ark_install::keep`'s, on a worker, and what it
//! left undone is read from the data root, so it can be gone on with after
//! ick was closed.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ark_install::keep::{self, End, Far, Move, Place, Stage};
use serde_json::{Value, json};

use super::App;
use super::games::left_words;
use super::new_map::wake;

/// How long a look at where they are stands.
const FRESH: Duration = Duration::from_secs(2);
/// How long a move runs before its pace says how long is left.
const PACE: Duration = Duration::from_secs(20);

/// How it stands with the folder of converted levels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keeping {
    /// They are where they are.
    Still,
    Moving {
        to: PathBuf,
        far: Far,
        left: Option<String>,
        /// It was asked to stop, and does after the file it is on.
        stopping: bool,
    },
    /// It was stopped, or ick was closed, or something went wrong.
    Paused {
        to: PathBuf,
        why: Option<String>,
        /// They are in the new folder already, and only the old files are
        /// left to go.
        cleared: bool,
    },
    /// Their folder can't be reached.
    Away(PathBuf),
}

struct Work {
    to: PathBuf,
    far: Arc<Mutex<Far>>,
    stop: Arc<AtomicBool>,
    rx: Receiver<Result<End, String>>,
    /// When the first file was begun, and how much was there by then.
    from: Option<(Instant, u64)>,
}

#[derive(Default)]
pub struct Keep {
    looked: Option<(Instant, Place, Option<Move>)>,
    work: Option<Work>,
    why: Option<String>,
}

impl App {
    fn games_kept_look(&mut self) -> (Place, Option<Move>) {
        if let Some((at, place, unfinished)) = &self.games.keep.looked
            && at.elapsed() < FRESH
        {
            return (place.clone(), unfinished.clone());
        }
        let data = self.data_root();
        let (place, unfinished) = (keep::place(&data), keep::unfinished(&data));
        self.games.keep.looked = Some((Instant::now(), place.clone(), unfinished.clone()));
        (place, unfinished)
    }

    /// Where the converted levels are.
    pub fn games_kept(&mut self) -> Place {
        self.games_kept_look().0
    }

    pub fn games_keeping(&mut self) -> Keeping {
        if let Some(work) = &self.games.keep.work {
            let far = *work.far.lock().unwrap_or_else(|e| e.into_inner());
            let left = work.from.filter(|_| !far.clearing).and_then(|(at, had)| pace(at.elapsed(), far.done.saturating_sub(had), far.total.saturating_sub(far.done)));
            return Keeping::Moving { to: work.to.clone(), far, left: left.map(left_words), stopping: work.stop.load(Ordering::Relaxed) };
        }
        let (place, unfinished) = self.games_kept_look();
        if let Some(m) = unfinished {
            return Keeping::Paused { to: m.goes_to(&self.data_root()), why: self.games.keep.why.clone(), cleared: m.stage != Stage::Copy };
        }
        if place.there { Keeping::Still } else { Keeping::Away(place.path) }
    }

    /// The converted levels are being moved.
    pub fn games_moving(&self) -> bool {
        self.games.keep.work.is_some()
    }

    /// Why nothing can be converted for where the converted levels are.
    pub(super) fn games_store_off(&self) -> Option<String> {
        if self.games_moving() {
            return Some("The converted levels are being moved. Convert it once that is done".to_owned());
        }
        let place = keep::place(&self.data_root());
        (!place.there).then(|| format!("The converted levels are kept in {}, which can't be reached now", place.path.display()))
    }

    /// Why they can't be moved now, if they can't.
    pub fn games_keep_off(&mut self) -> Option<&'static str> {
        if self.content_progress().is_some() {
            return Some("A game is being converted. They can be moved once that is done");
        }
        if self.games_freeing() {
            return Some("ick is making room now");
        }
        match self.games_keeping() {
            Keeping::Still => None,
            Keeping::Away(_) => Some("Their folder can't be reached now"),
            Keeping::Moving { .. } | Keeping::Paused { .. } => Some("They are being moved already"),
        }
    }

    /// Keep the converted levels in `folder`, or with none in ick's own
    /// again.
    pub fn games_keep_in(&mut self, folder: Option<&Path>) -> Result<(), String> {
        if let Some(why) = self.games_keep_off() {
            return Err(why.to_owned());
        }
        keep::begin(&self.data_root(), folder)?;
        self.games.keep.looked = None;
        self.games_keep_on()
    }

    /// Go on with the move that was begun.
    pub fn games_keep_on(&mut self) -> Result<(), String> {
        if self.games_moving() {
            return Ok(());
        }
        if self.content_progress().is_some() || self.games_freeing() {
            return Err("Levels are being converted or removed. Go on once that is done".to_owned());
        }
        let data = self.data_root();
        let to = keep::unfinished(&data).ok_or("Nothing is being moved")?.goes_to(&data);
        let (far, stop, (tx, rx)) = (Arc::new(Mutex::new(Far::default())), Arc::new(AtomicBool::new(false)), mpsc::channel());
        let (says, stops) = (far.clone(), stop.clone());
        let work = move || {
            let came = keep::run(&data, &stops, &mut |far| *says.lock().unwrap_or_else(|e| e.into_inner()) = far);
            let _ = tx.send(came);
            wake();
        };
        std::thread::Builder::new().name("studio-keep-levels".into()).spawn(work).map_err(|e| e.to_string())?;
        self.games.keep.why = None;
        self.games.keep.work = Some(Work { to, far, stop, rx, from: None });
        Ok(())
    }

    /// Stop the move after the file it is on.
    pub fn games_keep_stop(&mut self) {
        if let Some(work) = &self.games.keep.work {
            work.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Leave the converted levels where they were: the copies go.
    pub fn games_keep_leave(&mut self) -> Result<(), String> {
        if self.games_moving() {
            return Err("Stop it first".to_owned());
        }
        let left = keep::leave(&self.data_root());
        self.games.keep.looked = None;
        left.map(|()| self.games.keep.why = None)
    }

    /// The folder of the converted levels is `folder` now.
    pub fn games_keep_found(&mut self, folder: &Path) -> Result<(), String> {
        keep::found(&self.data_root(), folder)?;
        self.games.keep.looked = None;
        self.games_kept_elsewhere();
        Ok(())
    }

    /// Look again whether their folder is there.
    pub fn games_keep_look(&mut self) {
        self.games.keep.looked = None;
        self.games_kept_elsewhere();
    }

    fn games_kept_elsewhere(&mut self) {
        self.imports_forget();
        self.games_moved_on();
        self.content_rescan();
    }

    pub(super) fn poll_games_keep(&mut self) {
        let Some(work) = &mut self.games.keep.work else { return };
        let far = *work.far.lock().unwrap_or_else(|e| e.into_inner());
        if work.from.is_none() && far.total > 0 {
            work.from = Some((Instant::now(), far.done));
        }
        let came = match work.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("ick stopped moving them".to_owned()),
            Ok(came) => came,
        };
        let to = std::mem::take(&mut work.to);
        self.games_keep_ended(&to, came);
    }

    fn games_keep_ended(&mut self, to: &Path, came: Result<End, String>) {
        (self.games.keep.work, self.games.keep.looked) = (None, None);
        match came {
            Ok(End::Stopped) => {}
            Ok(End::Done) => {
                self.info(format!("The converted levels are in {} now", to.display()));
                self.games_kept_elsewhere();
            }
            Err(why) => {
                self.error(format!("The converted levels were not moved to {}: {why}", to.display()));
                self.games.keep.why = Some(why);
            }
        }
    }

    pub(super) fn games_keep_json(&mut self) -> Value {
        let place = self.games_kept();
        let moving = match self.games_keeping() {
            Keeping::Still | Keeping::Away(_) => Value::Null,
            Keeping::Moving { to, far, left, .. } => json!({"to": to, "runs": true, "done": far.done, "total": far.total, "clearing": far.clearing, "time_left": left}),
            Keeping::Paused { to, why, cleared } => json!({"to": to, "runs": false, "why": why, "clearing": cleared}),
        };
        json!({"path": place.path, "elsewhere": place.elsewhere, "there": place.there, "moving": moving})
    }

    /// Let the move end (tests).
    #[cfg(test)]
    pub(crate) fn wait_games_keep(&mut self) {
        if let Some(work) = self.games.keep.work.take() {
            let came = work.rx.recv().unwrap();
            self.games_keep_ended(&work.to, came);
        }
    }
}

/// How long `left` bytes take when `done` took `so_far`.
fn pace(so_far: Duration, done: u64, left: u64) -> Option<Duration> {
    (so_far >= PACE && done > 0).then(|| so_far.mul_f64(left as f64 / done as f64))
}

#[cfg(test)]
#[path = "games_keep_tests.rs"]
mod tests;
