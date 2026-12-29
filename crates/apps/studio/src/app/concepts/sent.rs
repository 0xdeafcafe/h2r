//! Which paintings of a paid set were asked for: one empty file each,
//! `<data root>/ai/sent/<set>/<view>/<sample>`. It outlives a restart, so a
//! call that may have reached the source is not made again under the same ID.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub(super) struct Sent {
    dir: PathBuf,
}

impl Sent {
    pub(super) fn new(root: &Path) -> Sent {
        Sent { dir: root.join("sent") }
    }

    /// Whether the call `id` (`<set>/<view>/<sample>`) went out before.
    pub(super) fn was(&self, id: &str) -> bool {
        self.dir.join(id).exists()
    }

    /// Before a call goes out. An error when it went out before, or when
    /// that cannot be kept: then it does not go.
    pub(super) fn mark(&self, id: &str) -> io::Result<()> {
        let at = self.dir.join(id);
        if let Some(dir) = at.parent() {
            fs::create_dir_all(dir)?;
        }
        OpenOptions::new().write(true).create_new(true).open(at).map(drop)
    }

    /// The source turned the call away before it painted: it may go again.
    pub(super) fn unmark(&self, id: &str) {
        let _ = fs::remove_file(self.dir.join(id));
    }
}
