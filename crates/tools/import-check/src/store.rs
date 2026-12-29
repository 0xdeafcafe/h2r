//! A temporary tag store that reads another one's Halo 2, for a test that
//! imports a whole map.
//!
//! The store with Halo 2 extracted is the owner's own: about 300,000 files,
//! never written. A temporary store holds a symbolic link to each file and
//! copies of the few files at the root. The store writes a file whole
//! beside its place and renames it there, which replaces a link and leaves
//! what it named alone, so an import cannot reach the owner's files through
//! one. A directory is always a real one, for the same reason.
//!
//! | In the store | In the temporary one |
//! |---|---|
//! | files at the root (`repo.txt`, `extract.toml`, `assets.idx`) | copied |
//! | `tags/`, `raw/`, `maps/` | a link each |
//! | `<game>/` and `tags/<game>/` of a game left out | not there |
//! | `logs/`, `studio/` | not there |

use std::io;
use std::path::{Path, PathBuf};

/// The directory the temporary stores are made in, set by `cargo xtask
/// import-check`, which removes it afterwards. Unset, they go in the
/// system's temporary directory and each is removed as its test ends.
pub const DIR_VAR: &str = "IMPORT_CHECK_DIR";

/// Root directories no import reads.
const UNREAD: [&str; 2] = ["logs", "studio"];
/// Threads that link files.
const LINKERS: usize = 4;

/// Makes `to` a store that reads `from`, with the tags and receipts of the
/// games `without` (`halo3`) left out.
///
/// # Errors
///
/// When a directory, a copy or a link cannot be made.
pub fn linked(from: &Path, to: &Path, without: &[&str]) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (name, path) = (entry.file_name(), entry.path());
        let named = |list: &[&str]| list.iter().any(|n| name == *n);
        if !path.is_dir() {
            std::fs::copy(&path, to.join(&name))?;
        } else if !named(&UNREAD) && !named(without) {
            dirs.push((path, to.join(&name)));
        }
    }
    // Two levels of directories spread the files over the threads.
    let mut jobs = Vec::new();
    for (path, dest) in dirs {
        std::fs::create_dir_all(&dest)?;
        let tags = path.file_name().is_some_and(|n| n == "tags");
        for entry in std::fs::read_dir(&path)? {
            let entry = entry?;
            let name = entry.file_name();
            if tags && without.iter().any(|n| name == *n) {
                continue;
            }
            jobs.push((entry.path(), dest.join(name)));
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        let work = || -> io::Result<()> {
            while let Some((from, to)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                mirror(from, to)?;
            }
            Ok(())
        };
        let threads: Vec<_> = (0..LINKERS).map(|_| s.spawn(work)).collect();
        threads.into_iter().try_for_each(|t| t.join().unwrap_or_else(|_| Err(io::Error::other("a linking thread panicked"))))
    })
}

fn mirror(from: &Path, to: &Path) -> io::Result<()> {
    if !from.is_dir() {
        return link(from, to);
    }
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        mirror(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(not(unix))]
fn link(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::copy(from, to).map(|_| ())
}

/// A data directory of a test's own, removed when it is dropped.
pub struct Data(PathBuf);

impl Data {
    /// An empty one for `name`.
    ///
    /// # Errors
    ///
    /// When the directory cannot be made.
    pub fn new(name: &str) -> io::Result<Self> {
        let parent = std::env::var_os(DIR_VAR).map_or_else(std::env::temp_dir, PathBuf::from);
        let dir = parent.join(format!("h2-import-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        // The system's temporary directory is itself a link on a Mac.
        Ok(Self(dir.canonicalize()?))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("{} not removed: {e}", self.0.display());
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn put(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn a_linked_store_reads_halo_2_and_writes_only_itself() {
        let owner = tempfile::tempdir().unwrap();
        for file in ["repo.txt", "raw/00/00aa", "tags/objects/a/b.bipd", "tags/halo3/c.bipd", "halo3/index", "halo1/index", "logs/x"] {
            put(owner.path(), file, "owner");
        }
        let data = Data::new("a_linked_store").unwrap();
        let root = data.path().join("tags");
        linked(owner.path(), &root, &["halo3"]).unwrap();
        for there in ["repo.txt", "raw/00/00aa", "tags/objects/a/b.bipd", "halo1/index"] {
            assert_eq!(std::fs::read_to_string(root.join(there)).unwrap(), "owner", "{there}");
        }
        for left_out in ["tags/halo3", "halo3", "logs"] {
            assert!(!root.join(left_out).exists(), "{left_out}");
        }
        // As the store writes: beside its place, then renamed there.
        put(&root, "tags/objects/a/tmp", "import");
        std::fs::rename(root.join("tags/objects/a/tmp"), root.join("tags/objects/a/b.bipd")).unwrap();
        put(&root, "raw/00/00bb", "import");
        std::fs::write(root.join("repo.txt"), "import").unwrap();
        assert_eq!(std::fs::read_to_string(owner.path().join("tags/objects/a/b.bipd")).unwrap(), "owner");
        assert_eq!(std::fs::read_to_string(owner.path().join("repo.txt")).unwrap(), "owner");
        assert!(!owner.path().join("raw/00/00bb").exists());
        let kept = data.path().to_owned();
        drop(data);
        assert!(!kept.exists());
        assert!(owner.path().join("raw/00/00aa").exists(), "removing the links leaves the files");
    }
}
