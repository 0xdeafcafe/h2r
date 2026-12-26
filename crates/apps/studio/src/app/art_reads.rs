//! What the art screens (Material, Effect, Picture) draw from the shown map:
//! pictures and models, each read on a worker so the window never waits on
//! the disc. A screen asks for one each frame until it is in, and has it
//! once: it keeps what it made of it on the device. Everywhere but the
//! window reads run inline ([`App::aside`]).

use std::sync::mpsc::{self, TryRecvError};

use map::TagId;
use native_render::gpu::Image;

use super::graph_picture::{self, Mesh};
use super::{App, tag_api};

/// Reads in flight at once: a material names eight pictures.
const AT_ONCE: usize = 4;

type Got<V> = Result<V, String>;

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
    pub(crate) fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Forgets what is in flight: the map is another one.
    fn clear(&mut self) {
        self.pending.clear();
    }

    /// The read of `key` once it is in. Started when it is not under way and
    /// there is room, by what `job` makes. Inline unless `aside`.
    fn get<J>(
        &mut self,
        key: &K,
        aside: bool,
        job: impl FnOnce() -> Result<J, String>,
    ) -> Option<Got<V>>
    where
        J: FnOnce() -> Got<V> + Send + 'static,
    {
        if let Some(i) = self.pending.iter().position(|(k, _)| k == key) {
            let got = match self.pending[i].1.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("the read stopped".to_owned()),
                Ok(got) => got,
            };
            self.pending.remove(i);
            return Some(got);
        }
        if aside && self.pending.len() >= AT_ONCE {
            return None;
        }
        let job = match job() {
            Ok(job) => job,
            Err(why) => return Some(Err(why)),
        };
        if !aside {
            return Some(job());
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("studio-art".into())
            .spawn(move || {
                let _ = tx.send(job());
                // The window takes it on its next turn.
                #[cfg(any(unix, windows))]
                crate::api::server::wake();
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

/// Which map reads are of: the open level's count of what it opened, and the
/// map browsed instead of it.
pub(crate) type MapKey = (u64, Option<String>);

/// The art screens' reads.
#[derive(Default)]
pub(crate) struct ArtReads {
    of: MapKey,
    images: Reads<String, Image>,
    meshes: Reads<TagId, Mesh>,
}

impl ArtReads {
    pub(crate) fn busy(&self) -> bool {
        self.images.busy() || self.meshes.busy()
    }
}

impl App {
    /// The map the art screens read from: what one keeps is of this map.
    pub(crate) fn art_map(&self) -> MapKey {
        (self.session.world_rev(), self.browsing().map(str::to_owned))
    }

    /// The reads of the map as it is now.
    fn art(&mut self) -> &mut ArtReads {
        let of = self.art_map();
        if self.art_reads.of != of {
            self.art_reads.images.clear();
            self.art_reads.meshes.clear();
            self.art_reads.of = of;
        }
        &mut self.art_reads
    }

    /// The bitmap at `path`, its first image, once it is read.
    pub(crate) fn art_image(&mut self, path: &str) -> Option<Got<Image>> {
        let aside = self.aside();
        let mut images = std::mem::take(&mut self.art().images);
        let got = images.get(&path.to_owned(), aside, || {
            let id = tag_api::find_tag(self.shown_tags(), &format!("bitm:{path}"))
                .ok_or_else(|| format!("this map has no picture {path}"))?;
            let map = self
                .shown_map()
                .map_err(|e| format!("{e}: a picture is a bitmap of the open map"))?;
            let path = path.to_owned();
            Ok(move || {
                let (mut map, mut files) = map.open()?;
                graph_picture::read_image(&mut map, &mut files, id)
                    .ok_or_else(|| format!("{path} did not decode"))
            })
        });
        self.art_reads.images = images;
        got
    }

    /// The model of `object` once it is read.
    pub(crate) fn art_mesh(&mut self, object: TagId) -> Option<Got<Mesh>> {
        let aside = self.aside();
        let mut meshes = std::mem::take(&mut self.art().meshes);
        let got = meshes.get(&object, aside, || {
            let map = self.shown_map()?;
            Ok(move || {
                let (mut map, mut files) = map.open()?;
                graph_picture::read_mesh(&mut map, &mut files, object)
            })
        });
        self.art_reads.meshes = meshes;
        got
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
    }
}
