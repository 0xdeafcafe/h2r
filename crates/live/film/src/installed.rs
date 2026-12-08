//! The simulation hooks this machine's game runs, for telling which films
//! it can replay (docs/live/theater-state/theater.md, "Films an update
//! retired").
//!
//! A film replays only on the simulation hooks it was recorded with. Each
//! game the player starts writes its hook digest into the data root's
//! films folder; Theater's list and Studio's Films page compare each film
//! against it, say why a film recorded before a change cannot play and
//! offer no Watch for it.

use std::path::{Path, PathBuf};

/// What an older film says, in Theater and in Studio.
pub const OLDER_HOOKS: &str =
    "Recorded before a game update changed how matches play, so this version can't replay it.";

/// `<data>/films/.simulation-hooks`: the digest the last game started on
/// this data root ran.
pub fn hooks_path(data: &Path) -> PathBuf {
    data.join("films").join(".simulation-hooks")
}

/// The digest the last game started on `data` ran, if one has run.
pub fn read_hooks(data: &Path) -> Option<String> {
    let text = std::fs::read_to_string(hooks_path(data)).ok()?;
    let digest = text.trim();
    (!digest.is_empty()).then(|| digest.to_owned())
}

/// Note the digest a game on `data` runs. A failure is said once and
/// changes nothing else: the films still list, and a Watch of an older
/// film is refused when it starts.
pub fn write_hooks(data: &Path, digest: &str) {
    let path = hooks_path(data);
    if read_hooks(data).as_deref() == Some(digest) {
        return;
    }
    let result = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, format!("{digest}\n")));
    if let Err(e) = result {
        eprintln!("theater: noting this game's simulation hooks in {}: {e}", path.display());
    }
}

impl crate::LibraryEntry {
    /// The film was recorded with other simulation hooks than `installed`,
    /// so this game cannot replay it. A film too old to carry a digest is
    /// not judged here.
    pub fn predates(&self, installed: &str) -> bool {
        self.version >= 3 && self.simulation_hooks.as_deref().is_some_and(|h| h != installed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_round_trips_and_a_missing_one_reads_as_none() {
        let dir = std::env::temp_dir().join(format!("film-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_hooks(&dir), None);
        write_hooks(&dir, "abc");
        assert_eq!(read_hooks(&dir).as_deref(), Some("abc"));
        write_hooks(&dir, "def");
        assert_eq!(read_hooks(&dir).as_deref(), Some("def"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
