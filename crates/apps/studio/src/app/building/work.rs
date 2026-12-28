//! The Building tool's one job at a time, on a thread of its own. The
//! browser's twin is `app/browser/building_work.rs`.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::Duration;

use building_kit::Style;
use editor_core::MapSource;
use level_read::chunks::Ready;

use super::Of;
use super::job::{Done, Ended, Job, Progress, Say};
use crate::app::App;
use crate::app::structure::StructureError::{self, Failed, NoDocument};

pub(crate) struct Work {
    say: Say,
    ended: Receiver<Ended>,
}

impl Work {
    pub(crate) fn progress(&self) -> Progress {
        self.say.progress()
    }

    pub(crate) fn stop(&self) {
        self.say.stop();
    }

    /// What there is to show before it is done.
    pub(super) fn early(&self) -> Option<Done> {
        self.say.take_early()
    }

    fn ended(&mut self) -> Option<Ended> {
        match self.ended.try_recv() {
            Ok(ended) => Some(ended),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(short()),
        }
    }

    fn wait(&mut self, long: Duration) -> Option<Ended> {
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
fn start(style: Style, had: Option<Arc<Ready>>, disc: Option<MapSource>, doing: &str, mut job: Job) -> Result<Work, String> {
    let say = Say::default();
    let (doing, own) = (doing.to_owned(), say.clone());
    match had {
        Some(_) => say.doing(&doing),
        None => say.doing(&format!("Reading the levels of {}", style.name)),
    }
    let (tx, ended) = mpsc::channel();
    let run = move || {
        let is_read = had.is_none();
        let ready = match (had, disc) {
            (Some(ready), _) => ready,
            (None, Some(disc)) => {
                let mut next = |read, of| {
                    own.at(read, of);
                    !own.stopped()
                };
                match Ready::open_while(&agent_proto::cache_dir(), &disc, &style, false, &mut next) {
                    Ok(Some(ready)) => Arc::new(ready),
                    Ok(None) => return (None, Ok(Done::Stopped)),
                    Err(e) => return (None, Err(format!("{e:#}"))),
                }
            }
            (None, None) => return (None, Err("there is no disc to read".into())),
        };
        let read = is_read.then(|| ready.clone());
        if own.stopped() {
            return (read, Ok(Done::Stopped));
        }
        own.doing(&doing);
        loop {
            if let Some(done) = job(&ready, &own) {
                return (read, done);
            }
        }
    };
    std::thread::Builder::new()
        .name("buildings".into())
        .spawn(move || {
            // Nobody listens once Studio closes.
            let _ = tx.send(run());
        })
        .map_err(|e| format!("the Building tool has no thread to work on: {e}"))?;
    Ok(Work { say, ended })
}

impl App {
    /// Starts `job` with the structures of `of`, read off the disc first when
    /// they are not at hand.
    pub(super) fn building_start(&mut self, of: Of, doing: &str, job: Job) -> Result<Work, StructureError> {
        let (style, had) = match of {
            Of::Ready(ready) => (ready.style.clone(), Some(ready)),
            Of::Style(style) | Of::Form(style, _) => {
                let sources = self.halo2_sources();
                let had = self.building.ready.as_ref();
                let had = had.filter(|(of, ready)| *of == sources && ready.style.key == style.key);
                let had = had.map(|(_, ready)| ready.clone());
                (style, had)
            }
        };
        let disc = match had {
            Some(_) => None,
            None => Some(self.whole_disc().ok_or_else(|| NoDocument("open your Halo 2 disc first".into()))?),
        };
        start(style, had, disc, doing, job).map_err(Failed)
    }

    /// What the job that runs ended with, once it has.
    pub(super) fn building_turn(&mut self) -> Option<Ended> {
        self.building.work.as_mut().and_then(Work::ended)
    }

    /// Waits up to `long` for the job that runs. False while it still does.
    pub(crate) fn wait_building(&mut self, long: Duration) -> bool {
        let ended = self.building.work.as_mut().and_then(|w| w.wait(long));
        self.building_ended(ended);
        self.building.work.is_none()
    }

    /// The styles of the disc at hand, the ones chosen by hand first.
    pub(super) fn building_disc_styles(&self) -> Result<Vec<Style>, StructureError> {
        let disc = self
            .whole_disc()
            .ok_or_else(|| NoDocument("buildings are made of a Halo 2 disc's own: open one, or its maps folder".into()))?;
        level_read::chunks::styles(&disc).map_err(|e| Failed(format!("{e:#}")))
    }
}
