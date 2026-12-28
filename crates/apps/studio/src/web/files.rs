//! Studio's files in the browser (docs/apps/studio-web/studio-crates.md,
//! "Opening a map in a document"): a memory file system for what the tools
//! write, with the open map read-only at `/maps/<name>.map` over it, and
//! the shared caches a level's scenario document reads beside it.
//!
//! Each file holds the byte ranges the disc worker sent. A document
//! opens it by its path, as the native editor's do. A read of a byte that
//! was not sent is an error that names the offset, or inside
//! `DiscBytes::read` is asked for (`h2_web::on_demand`).

use std::io;
use std::sync::Arc;

use h2_web::on_demand::DiscBytes;
use h2_web::scenario::maps_path;
use hostfs::{Fs, MemFs, Overlay};

/// The folder of what the tools write: their packages.
pub const DATA: &str = "/data";

/// The names shared with the host are rooted under `/data` and use slashes.
pub(super) fn data_file(path: &str) -> bool {
    path.strip_prefix(DATA)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(workspace::h2pkg::safe_path)
}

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

    /// These files with the open map's own and its shared caches, and no
    /// other map.
    pub fn with_disc(&self, disc: &DiscBytes) -> io::Result<Self> {
        let mut all = Overlay::new(self.written.clone());
        for (name, file) in disc.files() {
            all.add(&maps_path(name), file)?;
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
    use hostfs::portable as fs;
    use std::path::Path;

    fn disc(name: &str, len: u64) -> DiscBytes {
        DiscBytes::new(vec![(name.to_owned(), len, None)], 0)
    }

    #[test]
    fn one_map_at_a_time_over_what_the_tools_wrote() {
        let files = Files::new();
        files.scoped(|| {
            fs::create_dir_all("/data").unwrap();
            fs::write("/data/kept.txt", "kept").unwrap();
        });
        let (path, next) = (Path::new("/maps/a.map"), Path::new("/maps/b.map"));
        let first = files.with_disc(&disc("a.map", 16)).unwrap();
        assert_eq!(first.scoped(|| fs::metadata(path).unwrap().len()), 16);
        let second = first.with_disc(&disc("b.map", 32)).unwrap();
        second.scoped(|| {
            assert_eq!(fs::metadata(next).unwrap().len(), 32);
            assert!(!fs::exists(path).unwrap(), "the map before is gone");
            assert_eq!(fs::read_to_string("/data/kept.txt").unwrap(), "kept");
            assert!(fs::write(next, "x").is_err(), "the visitor's map is read only");
        });
        let none = second.without_map();
        none.scoped(|| {
            assert!(!fs::exists(next).unwrap());
            assert_eq!(fs::read_to_string("/data/kept.txt").unwrap(), "kept");
        });
    }
}
