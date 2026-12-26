//! The moment a rebuild carries over (docs/apps/studio/engine-loop.md,
//! "The moment"): the old game's machine is saved before it ends
//! (`state.save`) and put back in the new one once its level is up
//! (`state.load`), so ticks, moved objects and a Spartan's place go on.
//!
//! ```text
//! Saving ─ saved ─> Ready ─ level up, same play copy ─> Loading ─ equal ─> Held
//!    │ refused        │ other copy, refused                │ broken, exit
//!    v                v                                    v
//!  Fresh            Fresh: this game goes on             Fresh: the game starts once more
//! ```
//!
//! A snapshot is only tried where it can be right: the code that writes one
//! is the same in both builds (`app::rebuild::state_code`), the old game's
//! level is the one it was started with, and the new game is given the same
//! play copy byte for byte. Everything else starts the level afresh, and
//! the answer says why.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use agent_proto::state::{Loaded, LoadParams, SaveParams, Saved, method as state};
use agent_proto::{RpcError, code};
use serde_json::{Value, json};
use workspace::serve::StorePreview;

use crate::app::App;
use crate::play::link::{self, Purpose};
use crate::play::{Play, Waiting, launch};

/// How long a save or a load may go unanswered: a call's own limit, and
/// time for the link to say so.
const ANSWER_WAIT: Duration = Duration::from_secs(15);
/// How long after its level is up a new game's start may take to settle.
const READY_WAIT: Duration = Duration::from_secs(20);

/// Where carrying the moment over is.
#[derive(Debug)]
pub(super) enum Step {
    /// The level starts afresh, and why.
    Fresh(String),
    /// The old game was asked to save itself.
    Saving(Instant),
    /// It did. The next game is to go on from it.
    Ready,
    /// The next game was asked to load it.
    Loading(Instant),
    /// It did, at this tick.
    Held(u64),
}

/// A file that goes with what names it.
#[derive(Debug)]
struct Passing(PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The level the old game was started with.
#[derive(Debug)]
enum Given {
    /// Its play copy, by a link of its own: the next start writes a new
    /// file over the first one's name.
    File(Passing),
    /// The store's image, by its hash: there is no play copy.
    Store(String),
}

impl Given {
    /// Keep the copy in `dir` for `level`, linked as `link`.
    fn keep(dir: &Path, level: &str, link: PathBuf) -> Result<Given, String> {
        if let Some(store) = StorePreview::read(dir).map_err(|e| e.to_string())? {
            return Ok(Given::Store(store.hash));
        }
        let file = launch::launch_copy(dir, level);
        let _ = std::fs::remove_file(&link);
        std::fs::hard_link(&file, &link).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Given::File(Passing(link)))
    }

    /// Whether the copy in `dir` for `level` is the same level, told on a
    /// thread: a play copy is a few hundred megabytes.
    fn compare(&self, dir: PathBuf, level: String) -> Receiver<bool> {
        let (send, receive) = mpsc::channel();
        let mine = match self {
            Given::File(file) => Ok(file.0.clone()),
            Given::Store(hash) => Err(hash.clone()),
        };
        std::thread::spawn(move || {
            let store = StorePreview::read(&dir).ok().flatten();
            let _ = send.send(match (mine, store) {
                (Ok(file), None) => same_bytes(&file, &launch::launch_copy(&dir, &level)).unwrap_or(false),
                (Err(hash), Some(store)) => hash == store.hash,
                _ => false,
            });
        });
        receive
    }
}

/// Whether two files hold the same bytes.
fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    const CHUNK: usize = 1 << 20;
    let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    let mut left = a.metadata()?.len();
    if left != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; CHUNK], vec![0; CHUNK]);
    while left > 0 {
        let n = left.min(CHUNK as u64) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}

/// Carrying one rebuild's moment over.
#[derive(Debug)]
pub(super) struct Moment {
    pub step: Step,
    copy: Option<Given>,
    /// The snapshot in the game's store, once it is written.
    snapshot: Option<Passing>,
    /// Whether the running game's play copy is the old one's: being told,
    /// then told that it is.
    telling: Option<Receiver<bool>>,
    same: bool,
}

impl Moment {
    fn fresh(why: impl Into<String>) -> Moment {
        Moment { step: Step::Fresh(why.into()), copy: None, snapshot: None, telling: None, same: false }
    }

    /// Whether the running game was asked to load it: what goes wrong
    /// then says nothing about the build.
    pub fn touched(&self) -> bool {
        matches!(self.step, Step::Loading(_) | Step::Held(_))
    }

    /// It is not carried over after all.
    pub fn give_up(&mut self, why: impl Into<String>) {
        *self = Moment::fresh(why);
    }

    /// Another game starts: its play copy is its own.
    pub fn next_game(&mut self) {
        self.telling = None;
        self.same = false;
    }
}

/// The snapshot's name in the game's store: one for each Studio.
fn name() -> String {
    format!("studio-rebuild-{}", std::process::id())
}

/// Whether a refused load left the game as it was. A game that says
/// otherwise, or says nothing of it, may be half another one.
fn left_alone(e: &RpcError) -> bool {
    let refused = [code::BUSY, code::INVALID_PARAMS, code::METHOD_NOT_FOUND, code::NOT_CONTROLLER, agent_proto::sim::REFUSED];
    refused.contains(&e.code) || e.message.contains("nothing was loaded") || e.message.contains("no machine snapshots")
}

impl Play {
    /// Ask the running game to save itself for the next one.
    pub(super) fn save_moment(&mut self, app: &App, now: Instant) -> Moment {
        match self.try_save_moment(app, now) {
            Ok(moment) => moment,
            Err(why) => Moment::fresh(why),
        }
    }

    fn try_save_moment(&mut self, app: &App, now: Instant) -> Result<Moment, String> {
        if app.rebuild.state_code_changed() {
            return Err("The code that saves a game's state is not known to be the same in both builds.".into());
        }
        if self.own_reloaded {
            return Err("The level was loaded again in the running game, and a snapshot cannot hold that.".into());
        }
        if !self.is_paired() || self.endpoint() != self.child_endpoint.as_ref() || !self.has_method(state::SAVE) {
            return Err("The running game offers no snapshots.".into());
        }
        let (Some(dir), Some((level, _))) = (&self.own_copy, &self.own_game) else {
            return Err("The running game has no play copy to compare the next one's with.".into());
        };
        let root = launch::scratch();
        let copy = std::fs::create_dir_all(&root)
            .map_err(|e| e.to_string())
            .and_then(|()| Given::keep(dir, level, root.join(format!("moment-{}.map", self.launches))))
            .map_err(|e| format!("The running game's play copy could not be kept: {e}."))?;
        let params = SaveParams { name: name(), replace: true, ..Default::default() };
        self.call(state::SAVE, json!(params), Purpose::Moment(self.launches));
        Ok(Moment { step: Step::Saving(now), copy: Some(copy), snapshot: None, telling: None, same: false })
    }

    /// The old game's side, once a frame: true when it may end.
    pub(super) fn moment_saved(&mut self, now: Instant) -> bool {
        let gone = self.child.is_none();
        let Some(restart) = &mut self.restart else { return true };
        let Step::Saving(asked) = restart.moment.step else { return true };
        if gone {
            restart.moment.give_up("The running game ended before it had saved its state.");
        } else if now.saturating_duration_since(asked) >= ANSWER_WAIT {
            restart.moment.give_up("The running game did not answer when it was asked to save its state.");
        } else {
            return false;
        }
        true
    }

    /// The new game's side, once a frame from its level on: true when it
    /// stands where it is going to.
    pub(super) fn moment_settled(&mut self, now: Instant) -> bool {
        let settled = self.waiting == Waiting::Idle && self.pending_spawn.is_none();
        let offers = self.has_method(state::LOAD);
        let place = self.own_copy.clone().zip(self.own_game.as_ref().map(|(level, _)| level.clone()));
        let Some(restart) = &mut self.restart else { return true };
        let up = restart.since + Duration::from_secs_f64(restart.boot_s.unwrap_or_default());
        let moment = &mut restart.moment;
        match moment.step {
            Step::Fresh(_) | Step::Held(_) => return true,
            Step::Saving(_) => return false,
            Step::Loading(asked) => {
                if now.saturating_duration_since(asked) >= ANSWER_WAIT {
                    moment.give_up("The new game did not answer when it was asked to go on from the old one's state.");
                    restart.start_due = true;
                }
                return false;
            }
            Step::Ready => {}
        }
        let (Some(copy), Some((dir, level))) = (&moment.copy, place) else {
            moment.give_up("The new game has no play copy to compare.");
            return true;
        };
        if !moment.same {
            let told = moment.telling.get_or_insert_with(|| copy.compare(dir, level)).try_recv();
            match told {
                Ok(true) => moment.same = true,
                Err(TryRecvError::Empty) => return false,
                Ok(false) | Err(TryRecvError::Disconnected) => {
                    moment.give_up("The level has edits the old game was not started with.");
                    return true;
                }
            }
        }
        if !settled {
            if now.saturating_duration_since(up) < READY_WAIT {
                return false;
            }
            moment.give_up("The new game's start did not settle in time.");
            return true;
        }
        if !offers {
            moment.give_up("The new game offers no snapshots.");
            return true;
        }
        moment.step = Step::Loading(now);
        let params = LoadParams { name: name(), ..Default::default() };
        self.call(state::LOAD, json!(params), Purpose::Moment(self.launches));
        false
    }

    /// A save's or a load's answer from the game of `launch`.
    pub(in crate::play) fn moment_answer(&mut self, app: &App, launch: u32, result: Result<Value, RpcError>) {
        if launch != self.launches {
            return;
        }
        let places = self.places_view(app);
        let Some(restart) = &mut self.restart else { return };
        let moment = &mut restart.moment;
        let loading = match moment.step {
            Step::Saving(_) => false,
            Step::Loading(_) => true,
            _ => return,
        };
        match (loading, result) {
            (false, Ok(v)) => {
                let saved: Saved = serde_json::from_value(v).unwrap_or_default();
                // Only the file this name was written to goes with it.
                let file = PathBuf::from(saved.path);
                let mine = file.file_stem().is_some_and(|stem| *stem == *name());
                moment.snapshot = mine.then_some(Passing(file));
                moment.step = Step::Ready;
            }
            (false, Err(e)) if link::timed_out(&e) => {
                moment.give_up("The running game did not answer when it was asked to save its state.");
            }
            (false, Err(e)) => {
                moment.give_up(format!("The running game did not save its state: {}", e.message));
            }
            (true, Ok(v)) => {
                let loaded: Loaded = serde_json::from_value(v).unwrap_or_default();
                if loaded.hash.checked && !loaded.hash.equal {
                    moment.give_up("The new game's memory was not the old one's after the load.");
                    restart.start_due = true;
                    return;
                }
                moment.step = Step::Held(loaded.tick);
                // The level is another one to the World, as after a reload:
                // the first frame it shows is from after the load, with the
                // editor's camera in it, and the edits may go on.
                self.world_cut.reload(places);
                self.edits.own_start |= self.live_edits;
            }
            (true, Err(e)) => {
                moment.give_up(format!("The new game did not go on from the old one's state: {}", e.message));
                restart.start_due = !left_alone(&e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_the_same_by_their_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        let mut bytes = vec![7u8; (1 << 20) + 9];
        std::fs::write(&a, &bytes).unwrap();
        std::fs::write(&b, &bytes).unwrap();
        assert!(same_bytes(&a, &b).unwrap());
        // Two words changed over: a sum of the file would not see it.
        (bytes[1 << 20], bytes[3]) = (1, 2);
        std::fs::write(&a, &bytes).unwrap();
        (bytes[1 << 20], bytes[3]) = (2, 1);
        std::fs::write(&b, &bytes).unwrap();
        assert!(!same_bytes(&a, &b).unwrap());
        std::fs::write(&b, &bytes[..9]).unwrap();
        assert!(!same_bytes(&a, &b).unwrap());
    }

    #[test]
    fn only_a_refusal_that_says_so_leaves_the_game_as_it_was() {
        let e = |code, message: &str| RpcError::new(code, message);
        assert!(left_alone(&e(code::BUSY, "the game was busy")));
        assert!(left_alone(&e(code::UNAVAILABLE, "kernel: section kcore is version 9 (nothing was loaded)")));
        assert!(!left_alone(&e(code::UNAVAILABLE, "xapi: short (guest, kernel loaded before it: load again or restart)")));
        assert!(!left_alone(&e(code::UNAVAILABLE, "no answer in 10s; the game is busy")));
    }
}
