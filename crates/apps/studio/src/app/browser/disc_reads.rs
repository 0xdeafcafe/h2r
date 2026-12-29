//! The browser's reads of the open map's files, under the names of the
//! native build's (`app/art_reads/aside.rs`). The page has one thread and
//! not the whole disc: a read runs in the frame that asks for it, and again
//! once the bytes it lacked are here (`h2_web::on_demand`).

use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use h2_web::on_demand::{DiscBytes, Wait};

use super::App;
use super::art_reads::{Got, Place, READING};

const NO_MAP: &str = "no map is open";

/// Places kept for reads that nobody asks for any more.
const PLACES: usize = 64;

/// What `job` makes of the disc once its bytes are here.
fn read<J, V>(from: Option<&DiscBytes>, wait: &mut Wait, job: impl FnOnce() -> Got<J>) -> Option<Got<V>>
where
    J: FnOnce() -> Got<V>,
{
    let Some(from) = from else { return Some(Err(NO_MAP.to_owned())) };
    let got = from.read(wait, || job().and_then(|job| job()));
    if got.is_none() {
        crate::perf::keep_drawing("disc read");
    }
    got.map(|got| got.and_then(|made| made))
}

/// Reads of one kind, by what they are of.
pub(crate) struct Reads<K, V> {
    waiting: Vec<(K, Wait)>,
    of: PhantomData<fn() -> V>,
}

impl<K, V> Default for Reads<K, V> {
    fn default() -> Self {
        Self { waiting: Vec::new(), of: PhantomData }
    }
}

impl<K: Clone + PartialEq, V> Reads<K, V> {
    /// The read of `key` once it is in, by what `job` makes.
    pub(in crate::app) fn get<J>(&mut self, key: &K, from: Option<DiscBytes>, job: impl FnOnce() -> Got<J>) -> Option<Got<V>>
    where
        J: FnOnce() -> Got<V>,
    {
        let i = self.waiting.iter().position(|(k, _)| k == key).unwrap_or_else(|| {
            if self.waiting.len() >= PLACES {
                self.waiting.remove(0);
            }
            self.waiting.push((key.clone(), Wait::default()));
            self.waiting.len() - 1
        });
        let got = read(from.as_ref(), &mut self.waiting[i].1, job)?;
        self.waiting.remove(i);
        Some(got)
    }
}

/// The reads of [`Disc`] whose bytes are on their way, the newest last.
#[derive(Clone, Default)]
pub(crate) struct Waits(Rc<RefCell<Vec<(Place, Wait)>>>);

impl Waits {
    /// Taken out while it runs: one read may be made inside another.
    fn take(&self, what: Place) -> Wait {
        let mut waits = self.0.borrow_mut();
        let at = waits.iter().position(|(w, _)| *w == what);
        at.map(|i| waits.remove(i).1).unwrap_or_default()
    }

    fn keep(&self, what: Place, wait: Wait) {
        let mut waits = self.0.borrow_mut();
        if waits.len() >= PLACES {
            waits.remove(0);
        }
        waits.push((what, wait));
    }
}

/// The open map's files, read in the frame that asks. It holds nothing of
/// the app, so a read can fill what the app keeps.
#[derive(Clone)]
pub(crate) struct Disc {
    from: Option<DiscBytes>,
    waits: Waits,
}

impl Disc {
    /// Files other than the open map's, with the places of the reads of them.
    pub(super) fn of(from: DiscBytes, waits: Waits) -> Self {
        Self { from: Some(from), waits }
    }

    /// Whether the job that runs lacks bytes, so that it stops before it
    /// follows what may be zeroes.
    pub(crate) fn lacks(&self) -> bool {
        self.from.as_ref().is_some_and(DiscBytes::lacks)
    }

    /// What `job` makes of them, or [`READING`] while their bytes are on
    /// their way. A run that lacks bytes sees zeroes in their place: what
    /// `job` filled then is not the disc's and has to be dropped.
    pub(crate) fn read<T>(&self, what: Place, job: impl FnOnce() -> Got<T>) -> Got<T> {
        let mut wait = self.waits.take(what);
        match read(self.from.as_ref(), &mut wait, || Ok(job)) {
            Some(got) => got,
            None => {
                self.waits.keep(what, wait);
                Err(READING.to_owned())
            }
        }
    }
}

impl App {
    pub(crate) fn disc(&self) -> Disc {
        Disc { from: self.start.bytes.clone(), waits: self.disc_waits.clone() }
    }
}

/// One thing read again as its tags are edited.
pub(crate) struct Again<T> {
    wait: Wait,
    busy: bool,
    of: PhantomData<fn() -> T>,
}

impl<T> Default for Again<T> {
    fn default() -> Self {
        Self { wait: Wait::default(), busy: false, of: PhantomData }
    }
}

impl<T> Again<T> {
    /// The read once it is in, with the count it is of: `now`, since it
    /// takes the document as it is each time it runs.
    pub(crate) fn poll<J>(&mut self, app: &App, now: u64, wanted: bool, job: impl FnOnce() -> Got<J>) -> Option<(u64, Got<Arc<Mutex<T>>>)>
    where
        J: FnOnce() -> Got<T>,
    {
        if !wanted {
            *self = Self::default();
            return None;
        }
        let got = read(app.start.bytes.as_ref(), &mut self.wait, job);
        self.busy = got.is_none();
        Some((now, got?.map(|made| Arc::new(Mutex::new(made)))))
    }

    /// Whether its bytes are on their way.
    pub(crate) fn busy(&self) -> bool {
        self.busy
    }
}

impl App {
    /// The files reads are of.
    pub(super) fn reads_from(&self) -> Option<DiscBytes> {
        self.start.bytes.clone()
    }
}
