//! Notice an already-running release when its executable path is replaced.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

const POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Eq, PartialEq)]
struct Identity {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
}

impl Identity {
    fn read(path: &std::path::Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata.modified().ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            len: metadata.len(),
            modified,
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
        })
    }
}

pub(super) struct Watcher {
    path: PathBuf,
    original: Identity,
    announced: bool,
    last_check: Instant,
    candidate: Option<(Identity, Instant)>,
}

impl Watcher {
    pub(super) fn from_current_exe() -> Option<Self> {
        let path = std::env::current_exe().ok()?;
        let original = Identity::read(&path)?;
        Some(Self {
            path,
            original,
            announced: false,
            last_check: Instant::now(),
            candidate: None,
        })
    }

    /// Returns true once the executable path names a newer release image.
    pub(super) fn updated(&mut self) -> bool {
        self.updated_at(Instant::now())
    }

    fn updated_at(&mut self, now: Instant) -> bool {
        if self.announced {
            return false;
        }
        if now.duration_since(self.last_check) < POLL_INTERVAL {
            return false;
        }
        self.last_check = now;
        let Some(current) = Identity::read(&self.path) else {
            // A rename may briefly leave no file at the path. Check again on
            // the next event-loop turn.
            self.candidate = None;
            return false;
        };
        if current == self.original {
            self.candidate = None;
            return false;
        }

        match self.candidate.take() {
            Some((candidate, since))
                if candidate == current && now.duration_since(since) >= POLL_INTERVAL =>
            {
                self.announced = true;
                true
            }
            _ => {
                // Require a stable identity across checks so in-place writes
                // are observed only after the executable has finished changing.
                self.candidate = Some((current, now));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn watcher(path: PathBuf, now: Instant) -> Watcher {
        Watcher {
            original: Identity::read(&path).unwrap(),
            path,
            announced: false,
            last_check: now,
            candidate: None,
        }
    }

    #[test]
    fn notices_a_stable_executable_replacement_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2-editor");
        let staged = dir.path().join("h2-editor.new");
        fs::write(&path, b"launch image").unwrap();
        fs::write(&staged, b"new release image").unwrap();

        let start = Instant::now();
        let mut watcher = watcher(path.clone(), start);
        fs::rename(&path, dir.path().join("h2-editor.old")).unwrap();
        fs::rename(&staged, &path).unwrap();

        assert!(!watcher.updated_at(start + POLL_INTERVAL));
        assert!(!watcher.updated_at(start + POLL_INTERVAL + Duration::from_millis(500)));
        assert!(watcher.updated_at(start + POLL_INTERVAL * 2));
        assert!(!watcher.updated_at(start + POLL_INTERVAL * 3));
    }

    #[test]
    fn notices_a_stable_in_place_change_by_size_and_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2-editor");
        fs::write(&path, b"launch image").unwrap();

        let start = Instant::now();
        let mut watcher = watcher(path.clone(), start);
        fs::write(&path, b"new release image with another size").unwrap();

        assert!(!watcher.updated_at(start + POLL_INTERVAL));
        assert!(watcher.updated_at(start + POLL_INTERVAL * 2));
    }
}
