//! The packages as they were read last, for every reader of the process. A
//! package is parsed and its files hashed once per change of its folder:
//! asking for one reads names, sizes and times, not the files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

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
type Stamp = Vec<(PathBuf, u64, SystemTime)>;

/// How long two writes may be apart and have the same time: Windows' clock
/// for files goes in steps of a sixty-fourth of a second.
const STEP: Duration = Duration::from_millis(100);

struct Kept {
    stamp: Stamp,
    /// Every file's time was well past when it was read, so a write since
    /// then has another.
    settled: bool,
    loaded: Arc<Loaded>,
}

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
    folder_at(dir, cfg!(feature = "native").then(SystemTime::now))
}

/// [`folder`], asked for at `asked`: the browser has no clock to say.
fn folder_at(dir: &Path, asked: Option<SystemTime>) -> Result<Arc<Loaded>, LoadError> {
    static KEPT: Mutex<BTreeMap<PathBuf, Kept>> = Mutex::new(BTreeMap::new());
    let kept = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    // Before the read: a write in between is seen the next time.
    let (Some(asked), Some(stamp)) = (asked, stamp(dir)) else { return Loaded::from_dir(dir).map(Arc::new) };
    if let Some(was) = kept().get(dir)
        && was.settled
        && was.stamp == stamp
    {
        return Ok(Arc::clone(&was.loaded));
    }
    // A time ahead of the clock was not given by it.
    let settled = stamp.iter().all(|(_, _, at)| match asked.duration_since(*at) {
        Ok(past) => past > STEP,
        Err(ahead) => ahead.duration() > STEP,
    });
    // Unlocked while it reads: another reader of another package goes on.
    let loaded = Loaded::from_dir(dir);
    let mut kept = kept();
    kept.retain(|dir, _| dir.exists());
    let loaded = match loaded {
        Ok(loaded) => loaded,
        Err(why) => {
            kept.remove(dir);
            return Err(why);
        }
    };
    let loaded = match kept.get(dir) {
        Some(was) if *was.loaded == loaded => Arc::clone(&was.loaded),
        _ => Arc::new(loaded),
    };
    kept.insert(dir.to_path_buf(), Kept { stamp, settled, loaded: Arc::clone(&loaded) });
    Ok(loaded)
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

    /// Two writes may have one time, and what they wrote one size.
    #[test]
    fn a_write_in_the_same_step_of_the_clock_is_seen() {
        let data = tempfile::tempdir().unwrap();
        package_doc::new(data.path(), "mine", "Mine").unwrap();
        let dir = package_doc::local_dir(data.path(), "mine").unwrap();
        let manifest = dir.join(content::package::MANIFEST_FILE);
        let at = SystemTime::now();
        let write = |text: &str| {
            std::fs::write(&manifest, text).unwrap();
            std::fs::File::options().write(true).open(&manifest).unwrap().set_modified(at).unwrap();
        };
        let text = std::fs::read_to_string(&manifest).unwrap();
        write(&text);
        assert_eq!(folder_at(&dir, Some(at)).unwrap().package.manifest.package.name, "Mine");
        write(&text.replace("Mine", "Ours"));
        let ours = folder_at(&dir, Some(at)).unwrap();
        assert_eq!(ours.package.manifest.package.name, "Ours");
        // The same package is the same answer, however often it is read.
        assert!(Arc::ptr_eq(&ours, &folder_at(&dir, Some(at + 10 * STEP)).unwrap()));
    }
}
