//! Pictures of files, by the file: each is read and decoded once, beside the
//! window ([`super::kept_read::Kept`]), and again only when the file is
//! another. For the small lists a page has: a set's paintings, an asset's
//! tries, a card's captures.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::kept_read::Kept;
use super::map_pack::Picture;

/// Which file a picture was made from: its time and size. `None` for one that
/// is never written over.
pub(crate) type Stamp = Option<(SystemTime, u64)>;

/// Reads a file as a picture; `None` for one that does not read.
pub(crate) type Reader = fn(&Path) -> Option<Arc<Picture>>;

/// The most files read at once: a full picture is tens of megabytes.
const AT_ONCE: usize = 3;

/// What there is of a file's picture now.
#[derive(Clone, Debug)]
pub(crate) enum Seen {
    /// It is being read, or its turn has not come.
    Reading,
    /// The file is not there or is no picture.
    Unreadable,
    Is(Arc<Picture>),
}

impl Seen {
    pub(crate) fn picture(self) -> Option<Arc<Picture>> {
        match self {
            Self::Is(picture) => Some(picture),
            Self::Reading | Self::Unreadable => None,
        }
    }
}

struct One {
    path: PathBuf,
    kept: Kept<Stamp, Option<Arc<Picture>>>,
}

/// The pictures of a page, the last asked for at the end.
#[derive(Default)]
pub(crate) struct FilePictures {
    all: Vec<One>,
    /// The most that are kept; none for no limit.
    most: Option<usize>,
}

impl FilePictures {
    /// No more than `most`: the one that came first goes first.
    pub(crate) fn at_most(most: usize) -> Self {
        Self { all: Vec::new(), most: Some(most) }
    }

    /// The picture of `path` as it was at `stamp`. While a newer one is read
    /// the one before stands. Read here and now unless `aside`.
    pub(crate) fn get(&mut self, path: &Path, stamp: Stamp, aside: bool, read: Reader) -> Seen {
        let at = self.all.iter().position(|one| one.path == path).unwrap_or_else(|| {
            if self.most.is_some_and(|most| self.all.len() >= most) {
                self.all.remove(0);
            }
            self.all.push(One { path: path.to_owned(), kept: Kept::default() });
            self.all.len() - 1
        });
        // One nobody asks for any more is done all the same.
        self.all.iter_mut().for_each(|one| one.kept.settle());
        let busy = aside && self.all.iter().filter(|one| one.kept.reads()).count() >= AT_ONCE;
        let one = &mut self.all[at];
        // Its own read is looked after whatever the others do.
        let answer = if busy && !one.kept.reads() {
            one.kept.last().map(|(_, picture)| (**picture).clone())
        } else {
            let job = || {
                let path = path.to_owned();
                move || {
                    crate::perf::reads_files("a picture from its file");
                    read(&path)
                }
            };
            one.kept.get(&stamp, aside, job).map(|(_, picture)| (**picture).clone())
        };
        match answer {
            Some(Some(picture)) => Seen::Is(picture),
            Some(None) => Seen::Unreadable,
            None if one.kept.stopped(&stamp) => Seen::Unreadable,
            None => Seen::Reading,
        }
    }
}

/// The stamp of the file at `path` now; `None` when there is none.
pub(crate) fn stamp(path: &Path) -> Stamp {
    let file = std::fs::metadata(path).ok()?;
    Some((file.modified().ok()?, file.len()))
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    static READS: AtomicUsize = AtomicUsize::new(0);

    fn counted(path: &Path) -> Option<Arc<Picture>> {
        READS.fetch_add(1, Ordering::Relaxed);
        (path != Path::new("none.png")).then(|| Arc::new(Picture { width: 1, height: 1, rgba: vec![0; 4] }))
    }

    /// Asked for every frame, a file is decoded once, and once more when it
    /// is written again; none of it by the thread that asks.
    #[test]
    fn a_file_is_decoded_once_until_it_is_another() {
        let mut pictures = FilePictures::default();
        let first = Some((SystemTime::UNIX_EPOCH, 4));
        let second = Some((SystemTime::UNIX_EPOCH + Duration::from_secs(1), 4));
        let until = |pictures: &mut FilePictures, path: &str, stamp| {
            let mine = crate::perf::watched::watch(|| {
                for _ in 0..5000 {
                    let seen = pictures.get(Path::new(path), stamp, true, counted);
                    let reads = pictures.all.iter().any(|one| one.kept.reads());
                    if !reads && !matches!(seen, Seen::Reading) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                panic!("{path} never came");
            });
            assert!(mine.reads.is_empty(), "{path} was read by the thread that draws");
        };
        for _ in 0..4 {
            until(&mut pictures, "a.png", first);
        }
        assert_eq!(READS.load(Ordering::Relaxed), 1);
        until(&mut pictures, "a.png", second);
        assert_eq!(READS.load(Ordering::Relaxed), 2);
        until(&mut pictures, "none.png", None);
        assert!(matches!(pictures.get(Path::new("none.png"), None, true, counted), Seen::Unreadable));
        assert_eq!(READS.load(Ordering::Relaxed), 3);
    }
}
