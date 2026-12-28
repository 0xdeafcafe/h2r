//! What building from single pieces does beside the window, each on a thread
//! of its own: reading a style's pieces a level at a time, reading what its
//! materials look like, and filling. The browser's twin is
//! `app/browser/building_rooms.rs`.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use building_kit::Style;
use building_rooms::fill::{Filling, Step};
use editor_core::MapSource;
use level_read::chunks::FOLDER;
use level_read::ready::{self, Shelf};
use level_read::rooms::{self, Pieces};
use native_render::gpu::Image;

use super::super::job::Say;
use super::{Came, InRooms, MORE};
use crate::app::App;

/// Why it cannot be done here: it can.
pub(super) const OFF: Option<&str> = None;

pub(super) type Disc = MapSource;
type Worker = (Receiver<Came>, Say);

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn rooms_source(&self) -> Option<Disc> {
        self.whole_disc()
    }
}

fn start(name: &str, job: impl FnOnce(Sender<Came>, Say) + Send + 'static) -> Result<Worker, String> {
    let (tx, rx) = mpsc::channel();
    let say = Say::default();
    let own = say.clone();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || job(tx, own))
        .map_err(|e| format!("the Building tool has no thread to work on: {e}"))?;
    Ok((rx, say))
}

/// Reads the pieces of `style`: what is kept of all its levels at once, then
/// each of the others as it is cut. A level another part of ick is cutting is
/// waited for, and not cut twice.
pub(super) fn pieces(disc: MapSource, style: Style) -> Result<Worker, String> {
    start("building-pieces", move |tx, _| {
        let dir = agent_proto::cache_dir().join(FOLDER);
        let shelf = Shelf::new(&disc, &style.levels, &dir);
        let send = || {
            let pieces = Pieces::on_the_shelf(&shelf, &style);
            pieces.levels.is_empty() || tx.send(Came::Pieces(pieces)).is_ok()
        };
        if !send() {
            return;
        }
        for level in &style.levels {
            if shelf.has_pieces(level) {
                continue;
            }
            if let Err(why) = ready::pieces(&disc, level, &dir) {
                // Nobody listens once Studio closes.
                let _ = tx.send(Came::Failed(format!("{level}: {why:#}")));
                continue;
            }
            if !send() {
                return;
            }
        }
    })
}

/// Reads what the materials look like, the most used first.
pub(super) fn paint(disc: MapSource, pieces: Arc<Pieces>) -> Result<Worker, String> {
    start("building-pictures", move |tx, say| {
        let mut each = |name: &str, p: structure_import::Picture| {
            let image = Image::from_rgba(p.width, p.height, p.rgba, Vec::new());
            tx.send(Came::Picture(name.to_owned(), image)).is_ok() && !say.stopped()
        };
        if let Err(why) = rooms::pictures(&disc, &pieces, &mut each) {
            let _ = tx.send(Came::Failed(format!("{why:#}")));
        }
    })
}

/// Fills `hand` with `seed`. `None` once it was stopped.
fn filled(hand: &InRooms, seed: u64, say: &Say, is_told: bool) -> Option<Result<InRooms, String>> {
    let library = &hand.pieces.library;
    let mut filling = match Filling::new(&hand.building, library, seed) {
        Ok(filling) => filling,
        Err(why) => return Some(Err(why.to_string())),
    };
    let mut done = 0;
    loop {
        if say.stopped() {
            return None;
        }
        let step = filling.step(library);
        if step == Step::Done {
            return Some(InRooms::new(filling.building, hand.pieces.clone()));
        }
        done += 1;
        if is_told {
            say.at(done, done + filling.open());
        }
    }
}

pub(super) fn fill(hand: Arc<InRooms>) -> Result<Worker, String> {
    let work = start("building-fill", move |tx, say| {
        if let Some(done) = filled(&hand, hand.building.seed, &say, true) {
            let _ = tx.send(Came::Filled(done.map(Box::new)));
        }
    })?;
    work.1.doing("Closing the open edges");
    Ok(work)
}

/// Fills it [`MORE`] times, with the seeds from `from` on.
pub(super) fn more(hand: Arc<InRooms>, from: u64) -> Result<Worker, String> {
    let work = start("building-more", move |tx, say| {
        for n in 0..MORE {
            say.at(n, MORE);
            let sent = match filled(&hand, from.wrapping_add(n as u64), &say, false) {
                None => return,
                Some(Ok(one)) => tx.send(Came::More(Box::new(one))),
                Some(Err(why)) => tx.send(Came::Failed(why)),
            };
            if sent.is_err() {
                return;
            }
        }
    })?;
    work.1.doing("Making more buildings");
    Ok(work)
}
