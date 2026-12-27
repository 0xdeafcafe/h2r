//! A sound's read in the browser, under the names of the native window's
//! (`app/audition_read.rs`): in the frame that asks, once the page's disc
//! worker has sent the bytes (`app/browser/disc_reads.rs`). The codec's
//! tables are read from the disc's own `default.xbe`, as natively.

use std::path::Path;
use std::sync::Arc;

use map::TagId;
use timeline::host_clock::Instant;

use super::super::App;
use super::super::art_reads::{READING, is_reading};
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

/// Takes asked of the disc at once: a take has a wait of its own, and so many
/// are kept (`app/browser/disc_reads.rs`).
const TAKES: usize = 16;

/// Sounds kept beside the one read last: the three parts of a looping sound's
/// track and one more, of which a new part is made alike.
const ASIDE: usize = 3;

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
        self.aside.clear();
        self.tables = None;
        self.reads = Reads::default();
        self.mouth = Default::default();
        self.replaced.clear();
        if self.now.take().is_some()
            && let Some(output) = &self.output
        {
            output.stop();
        }
    }

    /// Makes room for another sound to be the one read last.
    pub(super) fn set_aside(&mut self) {
        let Some(last) = self.loaded.take() else { return };
        if self.aside.len() >= ASIDE {
            self.aside.remove(0);
        }
        self.aside.push(last);
    }

    /// Makes sound `key` the one read last again, when it was kept.
    pub(super) fn bring_back(&mut self, key: &(String, TagId)) -> bool {
        let Some(at) = self.aside.iter().position(|l| l.key == *key) else { return false };
        let back = self.aside.remove(at);
        self.set_aside();
        self.loaded = Some(back);
        true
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

    /// Whether every take of sound `id` is read, which what writes over one of
    /// them copies. [`super::super::art_reads::READING`] until then.
    pub(in crate::app) fn sound_whole(&mut self, id: TagId) -> Result<(), String> {
        match self.sound_read_all(id) {
            SoundRead::Ready { .. } => Ok(()),
            SoundRead::Reading { .. } => Err(READING.to_owned()),
            SoundRead::Failed(why) => Err(why.to_string()),
        }
    }

    /// Sound `id` with the audio and the mouth of every take, so that what is
    /// kept of an answer about any of them is no answer of one still being
    /// read. Asked each frame until it is [`SoundRead::Ready`]. A take that
    /// does not read says so where it is asked for.
    pub fn sound_read_all(&mut self, id: TagId) -> SoundRead {
        let key = self.sound_key(id);
        let began = self.audition.reads.pending.as_ref().filter(|(k, _)| *k == key).map_or_else(Instant::now, |(_, at)| *at);
        let first = self.sound_read(id);
        if !matches!(first, SoundRead::Ready { .. }) || self.audition.loaded.as_ref().is_some_and(|l| l.whole) {
            return first;
        }
        let Ok(info) = self.sound_info(id) else { return first };
        let mut asked = 0;
        for (range, takes) in info.ranges.iter().enumerate() {
            for take in 0..takes.len() {
                if asked < TAKES {
                    let not = [self.sound_clip(id, range, take).err(), self.sound_mouth_stored(id, range, take).err()];
                    asked += usize::from(not.iter().flatten().any(|why| is_reading(&why.to_string())));
                }
            }
        }
        // Saving one mouth of a shared sound copies them all.
        if asked == 0 && self.sound_mouths_copied(id).is_err_and(|why| is_reading(&why.to_string())) {
            asked = 1;
        }
        if asked == 0 {
            if let Some(loaded) = &mut self.audition.loaded {
                loaded.whole = true;
            }
            return first;
        }
        let ms = began.elapsed().as_millis() as u64;
        self.audition.reads.pending = Some((key.clone(), began));
        SoundRead::Reading { map: key.0, ms }
    }

    /// Every take of sound `id` with its levels and its mouth.
    pub fn sound_rows(&mut self, id: TagId) -> Result<Vec<super::SoundRow>, SoundError> {
        self.measured_rows(id)
    }

    /// Forget sound `id`'s read, failed or done, so the next ask reads it
    /// again.
    pub fn sound_read_again(&mut self, id: TagId) {
        let key = self.sound_key(id);
        self.audition.reads.failed.take_if(|(k, _)| *k == key);
        self.audition.loaded.take_if(|l| l.key == key);
        self.audition.aside.retain(|l| l.key != key);
    }

    /// Gives the page's output what it plays next: once a frame.
    pub(crate) fn feed_sound(&mut self) {
        let fed = self.audition.output.as_ref().map_or(Ok(()), super::Output::pump);
        if let Err(why) = fed {
            self.error(why.to_string());
        }
    }
}
