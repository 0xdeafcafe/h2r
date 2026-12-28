//! What the Building tool's one job is: the steps it takes, how far it is and
//! what it ends with. Each build runs them its own way ([`super::work`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use building_chunks::{Fit, Made};
use level_read::chunks::Ready;

use super::{InHand, Standing};
use crate::app::map_pack::Picture;

/// How far a job is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Progress {
    pub doing: String,
    pub done: usize,
    /// 0 while that is not known.
    pub of: usize,
}

impl Progress {
    pub(crate) fn said(&self) -> String {
        let doing = &self.doing;
        match self.of {
            0 => format!("the Building tool is at work ({doing}): ask again in a little"),
            of => format!("the Building tool is at work ({doing}, {} of {of}): ask again in a little", self.done),
        }
    }
}

pub(super) type Shown = Option<Arc<Picture>>;

/// What a job ends with.
pub(crate) enum Done {
    Stopped,
    /// Each card with how far it turns. `shape` is the building they have the
    /// shape of.
    Offer { ready: Arc<Ready>, seed: u64, tried: usize, asked: usize, cards: Vec<(Made, Shown, f32)>, shape: Option<Arc<InHand>> },
    /// Another building came in hand.
    Opened { hand: Box<InHand>, name: String, file: Option<String>, standing: Option<Standing> },
    /// The one in hand changed.
    Changed(Box<InHand>),
    /// Another took its place and name: `by` is how far that turns, and
    /// `turn` how far from the one whose shape both have.
    Swapped { hand: Box<InHand>, by: f32, turn: f32 },
    Fits { of: Arc<InHand>, handle: String, list: Vec<(Fit, Shown)> },
}

/// The structures, when the job read them, and how it ended.
pub(crate) type Ended = (Option<Arc<Ready>>, Result<Done, String>);

/// The next step of a job with these structures: `None` while there are more.
pub(super) type Job = Box<dyn FnMut(&Arc<Ready>, &Say) -> Option<Result<Done, String>> + Send>;

/// What a job says how far it is with, and hears that it should stop. A clone
/// is of the same job.
#[derive(Clone, Default)]
pub(crate) struct Say {
    at: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    /// What there is to show before the job is done.
    early: Arc<Mutex<Option<Done>>>,
}

impl Say {
    pub(super) fn at(&self, done: usize, of: usize) {
        let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        (at.done, at.of) = (done, of);
    }

    pub(super) fn is(&self, at: Progress) {
        *self.at.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }

    pub(super) fn doing(&self, doing: &str) {
        self.is(Progress { doing: doing.to_owned(), ..Progress::default() });
    }

    pub(super) fn progress(&self) -> Progress {
        self.at.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Shows this meanwhile. Only the last that nobody took yet is kept.
    pub(super) fn early(&self, done: Done) {
        *self.early.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
    }

    pub(super) fn take_early(&self) -> Option<Done> {
        self.early.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}
