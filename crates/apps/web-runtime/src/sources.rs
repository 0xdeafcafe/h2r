//! The visitor's loose map folders (docs/apps/web-runtime/web-content.md,
//! "Other discs"): Halo 1 PC and Custom Edition `.map` files the page holds
//! one per read handle (`h2rt_source_file`), laid read-only at
//! `/sources/<path>` over the data root's file system ([`hostfs::Overlay`])
//! so the Halo 1 import reads their folders as `h2 import halo1 --ce DIR`
//! reads them natively ([`crate::halo1::convert`]). Nothing in them is
//! served or baked.

use crate::disc::DiscSource;
use crate::storage::SharedDisc;
use hostfs::{Fs, Overlay, ReadOnly};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where the files appear.
pub const MOUNT: &str = "/sources";

/// What a file is. The numbers are `h2rt_source_file`'s `kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A map of a Halo 1 PC or Custom Edition folder: its folder is one
    /// of the import's Custom Edition folders (`Request::ce`).
    Halo1Maps,
}

impl Kind {
    pub fn from_code(code: u32) -> Option<Kind> {
        (code == 0).then_some(Kind::Halo1Maps)
    }
}

impl<S: DiscSource + Send> ReadOnly for SharedDisc<S> {
    fn size(&self) -> u64 {
        vfs::ReadAt::size(self)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        vfs::ReadAt::read_at(self, offset, buf)
    }
}

struct Given {
    kind: Kind,
    /// Under [`MOUNT`].
    path: PathBuf,
    source: Arc<dyn ReadOnly>,
}

/// The files the page gave.
#[derive(Default)]
pub struct Sources {
    files: Vec<Given>,
}

impl Sources {
    /// `source` as the file at `path` in a picked folder ('/'-separated,
    /// the folder first: `h1pc/dangercanyon.map`), in place of one given
    /// at that path before. A path that is not a file inside a folder
    /// (empty names, `.`, `..`, `\`), or that is a folder of another file,
    /// is refused.
    pub fn add(&mut self, kind: Kind, path: &str, source: Arc<dyn ReadOnly>) -> Result<(), String> {
        let names: Vec<&str> = path.split('/').collect();
        let bad = |n: &&str| n.is_empty() || *n == "." || *n == ".." || n.contains(['\\', '\0']);
        if names.len() < 2 || names.iter().any(bad) {
            return Err(format!("{path:?}: not a file inside a folder"));
        }
        let at = names.iter().fold(PathBuf::from(MOUNT), |p, n| p.join(n));
        if self.files.iter().any(|g| g.path != at && (g.path.starts_with(&at) || at.starts_with(&g.path))) {
            return Err(format!("{path:?}: a file and a folder at one path"));
        }
        self.files.retain(|g| g.path != at);
        self.files.push(Given { kind, path: at, source });
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The folders holding Halo 1 maps, each once, in order:
    /// `/sources/h1pc`, `/sources/h1pcce`.
    pub fn halo1_folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|g| g.kind == Kind::Halo1Maps)
            .filter_map(|g| g.path.parent().map(Path::to_path_buf))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The files read-only over `base`.
    pub fn overlay(&self, base: Arc<dyn Fs>) -> Overlay {
        let mut o = Overlay::new(base);
        for g in &self.files {
            // `add` refused what the overlay would.
            let _ = o.add(&g.path, Arc::clone(&g.source));
        }
        o
    }
}

thread_local! {
    static GIVEN: RefCell<Sources> = RefCell::new(Sources::default());
    /// The overlay [`mount`] installed last.
    static MOUNTED: RefCell<Option<Arc<dyn Fs>>> = const { RefCell::new(None) };
}

/// Hold `source` as the file at `path` for the import ([`mount`]).
pub fn give(kind: Kind, path: &str, source: Arc<dyn ReadOnly>) -> Result<(), String> {
    GIVEN.with(|g| g.borrow_mut().add(kind, path, source))
}

/// Hold the page's `handle`-th file as the file at `path`, read through its
/// own block cache (`h2rt_source_file`, before `h2rt_data_open`).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn give_page(handle: u32, kind: Kind, path: &str) -> Result<(), String> {
    give(kind, path, Arc::new(SharedDisc::new(crate::disc::PageDisc::new(handle))))
}

/// Lay the given files over the data root's installed file system (the
/// kept pack `data_root::open` installed, else the visit's memory; the
/// Halo 1 import step, `crate::imports`), once per file system, and the
/// Halo 1 folders among them for the import.
/// Nothing given: nothing installed, no folders.
pub fn mount() -> Vec<PathBuf> {
    GIVEN.with(|g| {
        let given = g.borrow();
        if given.is_empty() {
            return Vec::new();
        }
        let base = hostfs::installed();
        let ours = MOUNTED.with(|m| m.borrow().as_ref().is_some_and(|o| Arc::ptr_eq(o, &base)));
        if !ours {
            let overlay: Arc<dyn Fs> = Arc::new(given.overlay(base));
            MOUNTED.with(|m| *m.borrow_mut() = Some(Arc::clone(&overlay)));
            hostfs::install(overlay);
        }
        given.halo1_folders()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::BytesDisc;
    use hostfs::portable as fs;
    use std::io::ErrorKind;

    fn map(bytes: &[u8]) -> Arc<dyn ReadOnly> {
        Arc::new(SharedDisc::new(BytesDisc(bytes.to_vec())))
    }

    fn given() -> Sources {
        let mut s = Sources::default();
        s.add(Kind::Halo1Maps, "h1pc/dangercanyon.map", map(b"canyon")).unwrap();
        s.add(Kind::Halo1Maps, "h1pc/bitmaps.map", map(b"bitmaps")).unwrap();
        s.add(Kind::Halo1Maps, "h1pcce/Yoyorast Island V2.map", map(b"yoyo")).unwrap();
        s
    }

    fn names(dir: &str) -> Vec<String> {
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect()
    }

    #[test]
    fn the_folders_list_and_read_under_sources_beside_the_data_root() {
        let base = Arc::new(hostfs::MemFs::new());
        hostfs::scoped(base.clone(), || fs::write("/data", b"x")).unwrap();
        hostfs::scoped(Arc::new(given().overlay(base)), || {
            assert_eq!(names("/"), ["data", "sources"]);
            assert_eq!(names("/sources"), ["h1pc", "h1pcce"]);
            assert_eq!(names("/sources/h1pc"), ["bitmaps.map", "dangercanyon.map"]);
            assert_eq!(fs::read("/sources/h1pcce/Yoyorast Island V2.map").unwrap(), b"yoyo");
            assert_eq!(fs::metadata("/sources/h1pc/dangercanyon.map").unwrap().len(), 6);
            assert!(fs::metadata("/sources/h1pc").unwrap().is_dir());
            assert_eq!(fs::read("/data").unwrap(), b"x");
        });
    }

    #[test]
    fn writes_under_sources_are_refused_and_the_rest_stays_writable() {
        hostfs::scoped(Arc::new(given().overlay(Arc::new(hostfs::MemFs::new()))), || {
            let denied = |r: std::io::Result<()>| assert_eq!(r.unwrap_err().kind(), ErrorKind::PermissionDenied);
            denied(fs::write("/sources/h1pc/dangercanyon.map", b"y"));
            denied(fs::write("/sources/h1pc/new.map", b"y"));
            denied(fs::create_dir("/sources/more"));
            denied(fs::remove_file("/sources/h1pc/bitmaps.map"));
            denied(fs::rename("/sources/h1pc/bitmaps.map", "/b.map"));
            fs::create_dir_all("/data/tags").unwrap();
            fs::write("/data/tags/a", b"a").unwrap();
            assert_eq!(fs::read("/sources/h1pc/dangercanyon.map").unwrap(), b"canyon");
        });
    }

    #[test]
    fn the_halo_1_folders_are_each_maps_folder_once() {
        assert_eq!(halo1_paths(&given()), ["/sources/h1pc", "/sources/h1pcce"]);
        assert!(Sources::default().halo1_folders().is_empty());
    }

    fn halo1_paths(s: &Sources) -> Vec<String> {
        s.halo1_folders().iter().map(|p| p.display().to_string()).collect()
    }

    #[test]
    fn a_path_that_is_not_a_file_in_a_folder_is_refused() {
        let mut s = given();
        for bad in ["loose.map", "", "h1pc//a.map", "../a.map", "h1pc/./a.map", "h1pc\\a.map", "h1pc/dangercanyon.map/x"] {
            assert!(s.add(Kind::Halo1Maps, bad, map(b"")).is_err(), "{bad:?}");
        }
        assert!(Kind::from_code(1).is_none() && Kind::from_code(0) == Some(Kind::Halo1Maps));
    }
}
