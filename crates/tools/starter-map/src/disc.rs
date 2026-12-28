//! Where a build reads the maps of the player's disc from
//! (docs/apps/studio/editor-scenario.md, "New maps").
//!
//! A computer has the room to hold each map it needs whole ([`Whole`]). A
//! browser has not: the shared caches alone are over 600 MiB, and a build
//! needs a small part of them, so there they are read where they lie
//! ([`Folder`]). The map that comes out is the same.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use content_kit::stage::memo::{BaseId, Memo, memo_for};

use crate::build::SHARED;

/// What a map of the disc is read with, or why it is not.
pub type Opened<T> = std::result::Result<T, String>;

/// The maps of a disc, each by its file stem.
pub trait Disc {
    /// One map's bytes.
    type File: Read + Seek + Send + 'static;

    /// The map `stem`, from its first byte.
    fn open(&self, stem: &str) -> Opened<Self::File>;

    /// The map `stem` twice, for two readers of it at once.
    fn pair(&self, stem: &str) -> Opened<[Self::File; 2]>;

    /// Runs `work`, which may open one map many times: a disc that reads each
    /// whole holds them until it is done.
    fn held<T>(&self, work: impl FnOnce() -> T) -> T {
        work()
    }

    /// The tags read so far of the base map and shared caches `files`, by
    /// stem: none, for files that are not known again.
    fn memo(&self, files: &[(&str, &Self::File)]) -> Arc<Mutex<Memo>> {
        let _ = files;
        Arc::default()
    }
}

/// How long a file of the disc is.
pub(crate) fn length(file: &mut impl Seek) -> Opened<u64> {
    let end = file.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    Ok(end)
}

/// Whether `stem` is one of the disc's shared caches.
fn is_shared(stem: &str) -> bool {
    SHARED.iter().any(|(name, _)| *name == stem)
}

/// The bytes of a whole map, held once however many read them.
#[derive(Clone)]
pub struct Bytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// A disc whose maps are each read whole. The shared caches are read once and
/// held, and every map while [`Disc::held`] runs.
pub struct Whole<'a> {
    read: &'a dyn Fn(&str) -> Opened<Vec<u8>>,
    kept: RefCell<BTreeMap<String, Bytes>>,
    all: Cell<bool>,
}

impl<'a> Whole<'a> {
    /// The maps `read` gives, by file stem.
    pub fn new(read: &'a dyn Fn(&str) -> Opened<Vec<u8>>) -> Whole<'a> {
        Whole { read, kept: RefCell::default(), all: Cell::new(false) }
    }
}

impl Disc for Whole<'_> {
    type File = Cursor<Bytes>;

    fn open(&self, stem: &str) -> Opened<Cursor<Bytes>> {
        if let Some(bytes) = self.kept.borrow().get(stem) {
            return Ok(Cursor::new(bytes.clone()));
        }
        let bytes = Bytes(Arc::new((self.read)(stem)?));
        if self.all.get() || is_shared(stem) {
            self.kept.borrow_mut().insert(stem.to_owned(), bytes.clone());
        }
        Ok(Cursor::new(bytes))
    }

    fn pair(&self, stem: &str) -> Opened<[Cursor<Bytes>; 2]> {
        let one = self.open(stem)?;
        Ok([one.clone(), one])
    }

    fn held<T>(&self, work: impl FnOnce() -> T) -> T {
        let was = self.all.replace(true);
        let out = work();
        self.all.set(was);
        if !was {
            self.kept.borrow_mut().retain(|stem, _| is_shared(stem));
        }
        out
    }

    /// The process's own for these files, so that a later build over them
    /// does not read their tags again.
    fn memo(&self, files: &[(&str, &Cursor<Bytes>)]) -> Arc<Mutex<Memo>> {
        memo_for(BaseId::of(files.iter().map(|(stem, file)| (*stem, file.get_ref().as_ref()))))
    }
}

/// A map in memory, or one of the disc: a built map is read beside the disc's
/// shared caches.
pub(crate) enum Either<F> {
    Held(Cursor<Vec<u8>>),
    Disc(F),
}

impl<F: Read> Read for Either<F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Either::Held(bytes) => bytes.read(buf),
            Either::Disc(file) => file.read(buf),
        }
    }
}

impl<F: Seek> Seek for Either<F> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        match self {
            Either::Held(bytes) => bytes.seek(to),
            Either::Disc(file) => file.seek(to),
        }
    }
}

/// A folder of maps (`<stem>.map`) on the file system of the data root, each
/// read where it lies.
pub struct Folder(pub PathBuf);

impl Disc for Folder {
    type File = hostfs::File;

    fn open(&self, stem: &str) -> Opened<hostfs::File> {
        let at = self.0.join(format!("{stem}.map"));
        hostfs::File::open(&at).map_err(|e| format!("{}: {e}", at.display()))
    }

    fn pair(&self, stem: &str) -> Opened<[hostfs::File; 2]> {
        Ok([self.open(stem)?, self.open(stem)?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(mut file: impl Read) -> String {
        let mut out = String::new();
        file.read_to_string(&mut out).expect("text");
        out
    }

    #[test]
    fn a_whole_shared_cache_is_read_once() {
        let asked = RefCell::new(Vec::new());
        let read = |stem: &str| {
            asked.borrow_mut().push(stem.to_owned());
            if stem == "gone" { Err("it is not there".to_owned()) } else { Ok(stem.as_bytes().to_vec()) }
        };
        let disc = Whole::new(&read);
        for stem in ["shared", "shared", "coagulation", "coagulation"] {
            assert_eq!(text(disc.open(stem).expect("a map")), stem);
        }
        let [a, b] = disc.pair("lockout").expect("a map");
        assert_eq!((text(a), text(b)), ("lockout".into(), "lockout".into()));
        assert_eq!(disc.open("gone").err().as_deref(), Some("it is not there"));
        assert_eq!(asked.into_inner(), ["shared", "coagulation", "coagulation", "lockout", "gone"]);
    }

    #[test]
    fn a_level_is_read_once_while_it_is_held() {
        let asked = RefCell::new(0);
        let read = |stem: &str| {
            *asked.borrow_mut() += 1;
            Ok(stem.as_bytes().to_vec())
        };
        let disc = Whole::new(&read);
        disc.held(|| {
            for _ in 0..3 {
                assert_eq!(text(disc.open("ascension").expect("a map")), "ascension");
            }
        });
        assert_eq!(*asked.borrow(), 1);
        disc.open("ascension").expect("a map");
        assert_eq!(*asked.borrow(), 2, "it is let go after");
    }

    #[test]
    fn a_folder_s_maps_are_read_apart() {
        let dir = tempfile::tempdir().expect("a folder");
        std::fs::write(dir.path().join("lockout.map"), "lockout").expect("a map");
        let disc = Folder(dir.path().to_owned());
        let [mut a, b] = disc.pair("lockout").expect("a map");
        assert_eq!(length(&mut a), Ok(7));
        assert_eq!((text(a), text(b)), ("lockout".into(), "lockout".into()), "one's place is not the other's");
        assert!(disc.open("gone").is_err());
    }
}
