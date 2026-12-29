//! Reads of the art screens on workers, so the window never waits on the
//! disc. The browser's are `app/browser/disc_reads.rs`'s.

use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex};

use super::super::App;
use super::{Got, Place};
use crate::viewport::level::Loading;

/// Reads in flight at once: a material names eight pictures.
const AT_ONCE: usize = 4;

/// Reads of one kind, by what they are of.
pub(crate) struct Reads<K, V> {
    pending: Vec<(K, mpsc::Receiver<Got<V>>)>,
}

impl<K, V> Default for Reads<K, V> {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
        }
    }
}

impl<K: Clone + PartialEq, V: Send + 'static> Reads<K, V> {
    #[cfg(test)]
    fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The read of `key` once it is in. Started when it is not under way and
    /// there is room, by what `job` makes. Unless `aside` it runs inline, and
    /// one a worker is at already is waited for.
    pub(in crate::app) fn get<J>(
        &mut self,
        key: &K,
        aside: bool,
        job: impl FnOnce() -> Result<J, String>,
    ) -> Option<Got<V>>
    where
        J: FnOnce() -> Got<V> + Send + 'static,
    {
        if let Some(i) = self.pending.iter().position(|(k, _)| k == key) {
            let rx = &self.pending[i].1;
            let read = if aside { rx.try_recv() } else { rx.recv().map_err(|_| TryRecvError::Disconnected) };
            let got = match read {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("the read stopped".to_owned()),
                Ok(got) => got,
            };
            self.pending.remove(i);
            return Some(got);
        }
        if aside && self.pending.len() >= AT_ONCE {
            // One that is in and that nobody came for makes room: what
            // asked for it is gone.
            let left = |(_, rx): &(K, mpsc::Receiver<Got<V>>)| {
                !matches!(rx.try_recv(), Err(TryRecvError::Empty))
            };
            let i = self.pending.iter().position(left)?;
            self.pending.remove(i);
        }
        let job = match job() {
            Ok(job) => job,
            Err(why) => return Some(Err(why)),
        };
        if !aside {
            return Some(job());
        }
        let (tx, rx) = mpsc::channel();
        let being_read = crate::app::being_read::BeingRead::begin();
        let spawned = std::thread::Builder::new()
            .name("studio-art".into())
            .spawn(move || {
                let _being_read = being_read;
                let _ = tx.send(job());
                // The window takes it on its next turn.
                #[cfg(feature = "native")]
                crate::app::new_map::wake();
            });
        match spawned {
            Ok(_) => {
                self.pending.push((key.clone(), rx));
                None
            }
            Err(e) => Some(Err(format!("a read could not start: {e}"))),
        }
    }
}

impl App {
    /// How a read runs here: on a worker, or inline.
    pub(in crate::app) fn reads_from(&self) -> bool {
        self.aside()
    }

    /// The executable's tables are read when a source is opened.
    pub(crate) fn tables_in(&self) -> bool {
        true
    }
}

/// The open map's files, read in the frame that asks. It holds nothing of
/// the app, so a read can fill what the app keeps.
pub(crate) struct Disc;

impl Disc {
    /// What `job` makes of them. In the browser it can say
    /// [`super::READING`] instead, and runs again when it is asked again.
    pub(crate) fn read<T>(&self, _: Place, job: impl FnOnce() -> Got<T>) -> Got<T> {
        job()
    }
}

impl App {
    pub(crate) fn disc(&self) -> Disc {
        Disc
    }
}

/// One thing read again as its tags are edited, one read at a time: the
/// count of the document's changes it was started at, and the read.
pub(crate) struct Again<T>(Option<(u64, Loading<T>)>);

impl<T> Default for Again<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Send + 'static> Again<T> {
    /// The read once it is in, with the count it is of. With none under way
    /// one is started when `wanted`, at the count `now`, by what `job` makes.
    pub(crate) fn poll<J>(
        &mut self,
        app: &App,
        now: u64,
        wanted: bool,
        job: impl FnOnce() -> Result<J, String>,
    ) -> Option<(u64, Got<Arc<Mutex<T>>>)>
    where
        J: FnOnce() -> Got<T> + Send + 'static,
    {
        if let Some((rev, loading)) = &mut self.0 {
            let done = loading.poll()?.clone();
            let rev = *rev;
            self.0 = None;
            return Some((rev, done));
        }
        if wanted {
            let started = match job() {
                Ok(job) if app.aside() => Loading::start(job),
                Ok(job) => Loading::Done(job().map(|made| Arc::new(Mutex::new(made)))),
                Err(why) => Loading::Done(Err(why)),
            };
            self.0 = Some((now, started));
        }
        None
    }

    /// Whether one is under way.
    pub(crate) fn busy(&self) -> bool {
        self.0.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(reads: &mut Reads<u32, u32>, key: u32, aside: bool) -> Option<Got<u32>> {
        reads.get(&key, aside, || Ok(move || Ok(key * 2)))
    }

    #[test]
    fn a_read_runs_inline_or_lands_later_and_is_given_once() {
        let mut reads = Reads::default();
        assert_eq!(read(&mut reads, 4, false), Some(Ok(8)));
        assert!(!reads.busy());
        assert_eq!(read(&mut reads, 5, true), None);
        assert!(reads.busy());
        let start = std::time::Instant::now();
        let got = loop {
            if let Some(got) = read(&mut reads, 5, true) {
                break got;
            }
            assert!(start.elapsed().as_secs() < 10, "it lands");
            std::thread::yield_now();
        };
        assert_eq!((got, reads.busy()), (Ok(10), false));
    }

    #[test]
    fn who_cannot_come_back_waits_for_a_read_under_way() {
        let mut reads: Reads<u32, u32> = Reads::default();
        let (go, gone) = mpsc::channel::<()>();
        let slow = move || {
            let _ = gone.recv();
            Ok(7)
        };
        assert_eq!(reads.get(&3, true, || Ok(slow)), None);
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            drop(go);
        });
        assert_eq!(read(&mut reads, 3, false), Some(Ok(7)), "the read under way, not another");
        assert!(!reads.busy());
        let _ = release.join();
    }

    #[test]
    fn a_read_on_its_way_is_told_from_one_that_failed() {
        let about = format!("the gun: {}", super::super::READING);
        assert!(super::super::is_reading(super::super::READING) && super::super::is_reading(&about));
        assert!(!super::super::is_reading("no map is open"));
        assert_eq!(Disc.read(("piece", 3), || Ok(7)), Ok(7));
    }

    #[test]
    fn a_read_that_cannot_start_says_why_and_only_so_many_run() {
        let mut reads: Reads<u32, u32> = Reads::default();
        let none = || Err::<fn() -> Got<u32>, _>("no map".to_owned());
        assert_eq!(reads.get(&1, true, none), Some(Err("no map".into())));
        let (hold, held) = mpsc::channel::<()>();
        let held = std::sync::Arc::new(std::sync::Mutex::new(held));
        for key in 0..=AT_ONCE as u32 {
            let held = held.clone();
            let job = move || {
                let _ = held.lock().map(|h| h.recv());
                Ok(key)
            };
            assert_eq!(reads.get(&key, true, || Ok(job)), None);
        }
        assert_eq!(reads.pending.len(), AT_ONCE);
        drop(hold);
        // Those are in and nobody comes for them: another one still starts.
        let start = std::time::Instant::now();
        while read(&mut reads, 99, true).is_none() {
            assert!(start.elapsed().as_secs() < 10, "it lands");
            std::thread::yield_now();
        }
    }
}
