//! A sound's read in the browser, under the names of the native window's
//! (`app/audition_read.rs`): in the frame that asks, once the page's disc
//! worker has sent the bytes (`app/browser/disc_reads.rs`). The codec's
//! tables are read from the disc's own `default.xbe`, as natively.

use std::path::Path;
use std::sync::Arc;

use map::TagId;
use timeline::host_clock::Instant;

use super::super::App;
use super::super::art_reads::is_reading;
use super::{Audition, NEEDS_EXECUTABLE, SoundError, load_tables};
use crate::web::shell::EXECUTABLE;

/// Where a read of the open map's sound is, for the window that draws it.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundRead {
    /// It is being read from `map`; first asked for `ms` ago.
    Reading { map: String, ms: u64 },
    /// Read: the calls that follow answer from what is kept.
    Ready { ms: u64 },
    Failed(SoundError),
}

type Key = (String, TagId);

/// The read asked for last.
#[derive(Default)]
pub(super) struct Reads {
    pending: Option<(Key, Instant)>,
    /// It is not asked for again until [`App::sound_read_again`].
    failed: Option<(Key, SoundError)>,
}

impl Reads {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
}

impl Audition {
    /// The map is closed: nothing read of it is kept, and nothing of it
    /// plays.
    pub(in crate::app) fn close_map(&mut self) {
        self.loaded = None;
        self.tables = None;
        self.reads = Reads::default();
        if self.now.take().is_some()
            && let Some(output) = &self.output
        {
            output.stop();
        }
    }
}

impl App {
    pub(in crate::app) fn sound_key(&self, id: TagId) -> (String, TagId) {
        (self.shown_map_name().unwrap_or_default().to_owned(), id)
    }

    /// The codec tables, from the open disc's executable (read once a map).
    pub(super) fn sound_tables(&mut self) -> Result<Arc<wma::Tables>, SoundError> {
        if let Some((_, tables)) = &self.audition.tables {
            return Ok(tables.clone());
        }
        if !self.start.bytes.as_ref().is_some_and(|disc| disc.has(EXECUTABLE)) {
            return Err(SoundError::Refused(NEEDS_EXECUTABLE.into()));
        }
        let path = Path::new(h2_web::scenario::MAPS).join(EXECUTABLE);
        let bytes = self.disc().read(("sound tables", 0), || hostfs::portable::read(&path).map_err(|e| e.to_string()))?;
        let tables = Arc::new(load_tables(&bytes)?);
        self.audition.tables = Some((String::new(), tables.clone()));
        Ok(tables)
    }

    /// Sound `id` read as far as its first take, which is what is played of
    /// it first. Asked each frame until it is [`SoundRead::Ready`].
    pub fn sound_read(&mut self, id: TagId) -> SoundRead {
        let key = self.sound_key(id);
        if let Some((_, why)) = self.audition.reads.failed.as_ref().filter(|(k, _)| *k == key) {
            return SoundRead::Failed(why.clone());
        }
        let began = match &self.audition.reads.pending {
            Some((k, began)) if *k == key => *began,
            _ => Instant::now(),
        };
        let first = self.sound_info(id).map(|info| info.ranges.iter().position(|takes| !takes.is_empty()));
        let got = first.and_then(|range| range.map_or(Ok(()), |range| self.sound_clip(id, range, 0).map(drop)));
        let ms = began.elapsed().as_millis() as u64;
        self.audition.reads.pending = None;
        match got {
            Ok(()) => SoundRead::Ready { ms },
            Err(why) if is_reading(&why.to_string()) => {
                self.audition.reads.pending = Some((key.clone(), began));
                SoundRead::Reading { map: key.0, ms }
            }
            Err(why) => {
                self.audition.reads.failed = Some((key, why.clone()));
                SoundRead::Failed(why)
            }
        }
    }

    /// Forget sound `id`'s read, failed or done, so the next ask reads it
    /// again.
    pub fn sound_read_again(&mut self, id: TagId) {
        let key = self.sound_key(id);
        self.audition.reads.failed.take_if(|(k, _)| *k == key);
        self.audition.loaded.take_if(|l| l.key == key);
    }

    /// Gives the page's output what it plays next: once a frame.
    pub(crate) fn feed_sound(&mut self) {
        let fed = self.audition.output.as_ref().map_or(Ok(()), super::Output::pump);
        if let Err(why) = fed {
            self.error(why.to_string());
        }
    }
}
