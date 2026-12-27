//! Studio's files in the browser (docs/apps/studio-web/studio-crates.md,
//! "Opening a map in a document"): a memory file system for what the tools
//! write, with the open map read-only at `/maps/<name>.map` over it, and
//! the shared caches a level's scenario document reads beside it.
//!
//! Each file holds the byte ranges the disc worker sent. A document
//! opens it by its path, as the native editor's do. A read of a byte that
//! was not sent is an error that names the offset.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use h2_web::ranges::SentMap;
use h2_web::scenario::maps_path;
use hostfs::{Fs, MemFs, Overlay};

/// The folder of what the tools write: their packages.
pub const DATA: &str = "/data";

/// Studio's file system with at most one map open in it.
pub struct Files {
    /// What the tools write, kept from one map to the next.
    written: Arc<MemFs>,
    all: Arc<dyn Fs>,
}

impl Default for Files {
    fn default() -> Self {
        Self::new()
    }
}

impl Files {
    /// No map yet.
    pub fn new() -> Self {
        let written = Arc::new(MemFs::new());
        Self { all: written.clone(), written }
    }

    /// These files with `map` as the one map, at the path returned.
    pub fn with_map(&self, file: &str, map: SentMap) -> io::Result<(Self, PathBuf)> {
        Ok((self.with_files(vec![(file.to_owned(), map)])?, maps_path(file)))
    }

    /// These files with a level's own and its shared caches', by name, and
    /// no other map.
    pub fn with_files(&self, files: Vec<(String, SentMap)>) -> io::Result<Self> {
        let mut all = Overlay::new(self.written.clone());
        for (name, map) in files {
            all.add(&maps_path(&name), Arc::new(map))?;
        }
        Ok(Self { written: Arc::clone(&self.written), all: Arc::new(all) })
    }

    /// The file system itself.
    pub fn fs(&self) -> &Arc<dyn Fs> {
        &self.all
    }

    /// These files with no map.
    pub fn without_map(&self) -> Self {
        Self { all: self.written.clone(), written: Arc::clone(&self.written) }
    }

    /// Goes up with every change to what the tools wrote.
    pub fn changes(&self) -> u64 {
        self.written.changes()
    }

    /// Run `f` with `hostfs::portable` on what the tools wrote alone.
    pub fn in_written<R>(&self, f: impl FnOnce() -> R) -> R {
        hostfs::portable::scoped(self.written.clone(), f)
    }

    /// Run `f` with `hostfs::portable` on these files, installed or not.
    pub fn scoped<R>(&self, f: impl FnOnce() -> R) -> R {
        hostfs::portable::scoped(Arc::clone(&self.all), f)
    }

    /// Make these the files every document opens through `hostfs`. On a
    /// native target `hostfs` is the disk, and this does nothing.
    pub fn install(&self) {
        #[cfg(target_arch = "wasm32")]
        hostfs::install(Arc::clone(&self.all));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use h2_web::ranges::Ranges;
    use hostfs::portable as fs;
    use std::path::Path;

    fn map(len: u64) -> SentMap {
        let mut ranges = Ranges::default();
        ranges.len = len;
        ranges.end = len;
        SentMap::new(ranges).unwrap()
    }

    #[test]
    fn one_map_at_a_time_over_what_the_tools_wrote() {
        let files = Files::new();
        files.scoped(|| {
            fs::create_dir_all("/data").unwrap();
            fs::write("/data/kept.txt", "kept").unwrap();
        });
        let (first, path) = files.with_map("a.map", map(16)).unwrap();
        assert_eq!(path, Path::new("/maps/a.map"));
        assert_eq!(first.scoped(|| fs::metadata(&path).unwrap().len()), 16);
        let (second, next) = first.with_map("b.map", map(32)).unwrap();
        second.scoped(|| {
            assert_eq!(fs::metadata(&next).unwrap().len(), 32);
            assert!(!fs::exists(&path).unwrap(), "the map before is gone");
            assert_eq!(fs::read_to_string("/data/kept.txt").unwrap(), "kept");
            assert!(fs::write(&next, "x").is_err(), "the visitor's map is read only");
        });
        let none = second.without_map();
        none.scoped(|| {
            assert!(!fs::exists(&next).unwrap());
            assert_eq!(fs::read_to_string("/data/kept.txt").unwrap(), "kept");
        });
    }
}
