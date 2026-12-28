//! The game's own code that draws its menus, by the names Studio calls it,
//! and the disc its pictures are read from (docs/apps/studio/design/ui-screens.md).
//! The browser build has these from `app/browser/screen_kit.rs`.
//!
//! A map's menus open on a thread in the window: the disc's fonts are rewritten
//! as the game serves them, which takes most of a second. Until then
//! [`DiscFiles::open`] answers [`READING`], as it does in the browser while
//! the bytes are on their way.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, TryRecvError};

pub(crate) use boot::ui_kit;

use super::art_reads::{Got, Place, READING};

/// A disc image, for the screens drawn from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiscFiles(PathBuf);

/// A map's menus that a thread is opening.
struct Opening {
    iso: PathBuf,
    map: String,
    disc: mpsc::Receiver<Got<ui_kit::preview::Disc>>,
}

thread_local! {
    /// Whether they are opened on a thread now ([`aside`]).
    static ASIDE: Cell<bool> = const { Cell::new(false) };
    static OPENING: RefCell<Vec<Opening>> = const { RefCell::new(Vec::new()) };
    /// How often [`READING`] was the answer.
    static MISSED: Cell<u64> = const { Cell::new(0) };
    /// Whether it was in the last [`DiscFiles::read`].
    static LACKS: Cell<bool> = const { Cell::new(false) };
}

/// Has the window's thread open them on a thread from now on, or there and
/// then: what an agent's call answers with needs them. What it was before.
pub(super) fn aside(on: bool) -> bool {
    ASIDE.replace(on)
}

impl DiscFiles {
    pub(super) fn at(iso: &Path) -> Self {
        Self(iso.to_path_buf())
    }

    /// The menu tags of `map` and what they draw with, or [`READING`].
    pub(super) fn open(&self, map: &str) -> Got<ui_kit::preview::Disc> {
        let (iso, name) = (self.0.clone(), map.to_owned());
        let away = ASIDE.get();
        let open = move || {
            crate::perf::reads_files("the disc's menus");
            let disc = ui_kit::preview::Disc::open_map(&iso, &name).map_err(|e| format!("{e:#}"));
            if away {
                // What the HUDs beside them are drawn with, for when one is opened.
                hud_edit::render::Fonts::find(&iso, true);
            }
            disc
        };
        OPENING.with_borrow_mut(|all| {
            // Those of a disc that is no longer the one shown go.
            all.retain(|o| o.iso == self.0);
            let at = all.iter().position(|o| o.map == map);
            if !ASIDE.get() {
                return match at {
                    Some(at) => all.remove(at).disc.recv().unwrap_or_else(|_| Err(STOPPED.to_owned())),
                    None => open(),
                };
            }
            match at.map(|at| (at, all[at].disc.try_recv())) {
                Some((at, Ok(got))) => {
                    all.remove(at);
                    return got;
                }
                Some((at, Err(TryRecvError::Disconnected))) => {
                    all.remove(at);
                    return Err(STOPPED.to_owned());
                }
                Some((_, Err(TryRecvError::Empty))) => {}
                None => {
                    let (tx, disc) = mpsc::channel();
                    let run = move || {
                        // Nobody listens once Studio closes.
                        let _ = tx.send(open());
                        super::new_map::wake();
                    };
                    std::thread::Builder::new().name("studio-menu-disc".into()).spawn(run).map_err(|e| format!("no thread to read it on: {e}"))?;
                    all.push(Opening { iso: self.0.clone(), map: map.to_owned(), disc });
                }
            }
            MISSED.set(MISSED.get() + 1);
            Err(READING.to_owned())
        })
    }

    /// What `job` makes of the disc. A map it asks for may still be opening
    /// ([`READING`]).
    pub(super) fn read<T>(&self, _what: Place, job: impl FnOnce() -> Got<T>) -> Got<T> {
        let before = MISSED.get();
        let got = job();
        LACKS.set(MISSED.get() != before);
        got
    }

    /// Whether the job read last lacked a map, so that nothing it made is
    /// kept.
    pub(super) fn lacks(&self) -> bool {
        LACKS.get()
    }
}

/// Said when the thread ended without an answer.
const STOPPED: &str = "reading the disc's menus stopped; the Log says why";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_opens_on_a_thread_and_nothing_made_meanwhile_is_kept() {
        let files = DiscFiles::at(Path::new("/nonexistent/disc.iso"));
        let read = || files.read(("a map", 0), || files.open("mainmenu").map(drop));
        let there = read().unwrap_err();
        assert!(!files.lacks(), "opened there and then: {there}");
        let was = aside(true);
        assert_eq!(read(), Err(READING.to_owned()));
        assert!(files.lacks());
        // One job over another lacks what the inner one did.
        let _ = files.read(("a picture", 0), || files.read(("a map", 0), || files.open("mainmenu").map(drop)));
        // An agent's call waits for the one under way.
        aside(false);
        assert_eq!(read(), Err(there));
        assert!(!files.lacks());
        aside(was);
    }
}
