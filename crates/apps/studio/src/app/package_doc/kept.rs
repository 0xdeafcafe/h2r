//! The packages as they were read last, for every reader of the process. A
//! package is parsed and its files hashed once per change of its folder:
//! asking for one reads names, sizes and times, not the files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use ::workspace::{LoadError, Loaded};

/// The game's own. They are of the build, so they are read once.
pub(super) fn baked() -> &'static [Arc<Loaded>] {
    static BAKED: OnceLock<Vec<Arc<Loaded>>> = OnceLock::new();
    BAKED.get_or_init(|| {
        #[cfg(feature = "native")]
        return boot::packages::baked().0.into_iter().map(Arc::new).collect();
        // The page has no built-in packages: those are the game's.
        #[cfg(not(feature = "native"))]
        Vec::new()
    })
}

/// What a folder's files were: every path, size and time.
type Stamp = Vec<(PathBuf, u64, std::time::SystemTime)>;
type Folders = BTreeMap<PathBuf, (Stamp, Arc<Loaded>)>;

/// None where a file has no time to go by (the browser's): it is read.
#[cfg(feature = "native")]
fn stamp(dir: &Path) -> Option<Stamp> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(&dir).ok()? {
            let path = e.ok()?.path();
            // Through a link, as the read goes. One that leads nowhere is no
            // file of the package.
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            if meta.is_dir() {
                dirs.push(path);
            } else {
                out.push((path, meta.len(), meta.modified().ok()?));
            }
        }
    }
    out.sort_unstable();
    Some(out)
}

#[cfg(not(feature = "native"))]
fn stamp(_: &Path) -> Option<Stamp> {
    None
}

/// The package in folder `dir`, read when a file of it is another.
pub(super) fn folder(dir: &Path) -> Result<Arc<Loaded>, LoadError> {
    static KEPT: Mutex<Folders> = Mutex::new(BTreeMap::new());
    let kept = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    // Before the read: a write in between is seen the next time.
    let Some(now) = stamp(dir) else { return Loaded::from_dir(dir).map(Arc::new) };
    if let Some((was, loaded)) = kept().get(dir)
        && *was == now
    {
        return Ok(Arc::clone(loaded));
    }
    // Unlocked while it reads: another reader of another package goes on.
    let loaded = Loaded::from_dir(dir).map(Arc::new);
    let mut kept = kept();
    kept.retain(|dir, _| dir.exists());
    match &loaded {
        Ok(loaded) => kept.insert(dir.to_path_buf(), (now, Arc::clone(loaded))),
        Err(_) => kept.remove(dir),
    };
    loaded
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::package_doc;

    #[test]
    fn a_package_is_read_again_only_when_a_file_of_it_is_another() {
        let data = tempfile::tempdir().unwrap();
        package_doc::new(data.path(), "mine", "Mine").unwrap();
        let dir = package_doc::local_dir(data.path(), "mine").unwrap();
        let first = folder(&dir).unwrap();
        assert!(Arc::ptr_eq(&first, &folder(&dir).unwrap()));
        let manifest = dir.join(content::package::MANIFEST_FILE);
        let text = std::fs::read_to_string(&manifest).unwrap().replace("Mine", "Another");
        std::fs::write(&manifest, text).unwrap();
        assert_eq!(folder(&dir).unwrap().package.manifest.package.name, "Another");
        // One that no longer reads is not given as it was.
        std::fs::write(&manifest, "no manifest").unwrap();
        assert!(folder(&dir).is_err());
    }
}
