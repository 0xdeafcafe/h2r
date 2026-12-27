//! The Building tool's one job at a time, on a thread of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use building_chunks::{Fit, Made};
use building_kit::Style;
use editor_core::MapSource;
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

type Shown = Option<Arc<Picture>>;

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

/// What a job says how far it is with, and hears that it should stop.
pub(crate) struct Say {
    at: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
}

impl Say {
    pub(crate) fn at(&self, done: usize, of: usize) {
        let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        (at.done, at.of) = (done, of);
    }

    fn doing(&self, doing: String) {
        *self.at.lock().unwrap_or_else(|e| e.into_inner()) = Progress { doing, ..Progress::default() };
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

pub(crate) struct Work {
    say: Say,
    ended: Receiver<Ended>,
}

impl Work {
    pub(crate) fn progress(&self) -> Progress {
        self.say.at.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn stop(&self) {
        self.say.stop.store(true, Ordering::Relaxed);
    }

    pub(super) fn ended(&mut self) -> Option<Ended> {
        match self.ended.try_recv() {
            Ok(ended) => Some(ended),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(short()),
        }
    }

    pub(super) fn wait(&mut self, long: Duration) -> Option<Ended> {
        match self.ended.recv_timeout(long) {
            Ok(ended) => Some(ended),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(short()),
        }
    }
}

fn short() -> Ended {
    (None, Err("the work stopped short".into()))
}

/// Starts `job` with the structures of `style`: `had`, or read from `disc`.
pub(super) fn start(
    style: Style,
    had: Option<Arc<Ready>>,
    disc: Option<MapSource>,
    doing: &str,
    job: impl FnOnce(&Arc<Ready>, &Say) -> Result<Done, String> + Send + 'static,
) -> Result<Work, String> {
    let (at, stop) = (Arc::new(Mutex::new(Progress::default())), Arc::new(AtomicBool::new(false)));
    let say = Say { at: at.clone(), stop: stop.clone() };
    let doing = doing.to_owned();
    say.doing(match had {
        Some(_) => doing.clone(),
        None => format!("Reading the structures of {}", style.name),
    });
    let (tx, ended) = mpsc::channel();
    let run = move || {
        let is_read = had.is_none();
        let ready = match (had, disc) {
            (Some(ready), _) => ready,
            (None, Some(disc)) => match Ready::open(&agent_proto::cache_dir(), &disc, &style, false) {
                Ok(ready) => Arc::new(ready),
                Err(e) => return (None, Err(format!("{e:#}"))),
            },
            (None, None) => return (None, Err("there is no disc to read".into())),
        };
        let read = is_read.then(|| ready.clone());
        if say.stopped() {
            return (read, Ok(Done::Stopped));
        }
        say.doing(doing);
        (read, job(&ready, &say))
    };
    std::thread::Builder::new()
        .name("buildings".into())
        .spawn(move || {
            // Nobody listens once Studio closes.
            let _ = tx.send(run());
        })
        .map_err(|e| format!("the Building tool has no thread to work on: {e}"))?;
    Ok(Work { say: Say { at, stop }, ended })
}
