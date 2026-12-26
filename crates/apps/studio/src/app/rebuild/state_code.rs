//! Whether a build changed the code that writes a machine snapshot
//! (docs/apps/studio/engine-loop.md, "The moment").
//!
//! A snapshot's key is the game image and its switches
//! (`snapshot::BuildKey`). It does not see the Rust that lays a section
//! out, so a new `h2` can be given a snapshot it reads wrongly. Studio has
//! the sources both were built from: when those of the sections differ, the
//! moment is not carried over.
//!
//! The sources that count ([`StateCode::read`]):
//!
//! - every source of a crate that depends on `snapshot`, and `snapshot`
//!   itself: the machine's own parts and the glue;
//! - in any other game crate, a file that declares a section
//!   (`SnapshotPolicy::section`). Most engine files hold no saved state, so
//!   an ordinary engine edit keeps the moment.
//!
//! A saved type that is defined in a third place is not seen.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a feature that saves state declares.
const SECTION: &str = "SnapshotPolicy::section";
/// Crate groups no part of the running game's state is in.
const NOT_THE_GAME: [&str; 2] = ["apps", "tools"];

/// The sources that write a snapshot, as they were read.
#[derive(Debug)]
pub(super) struct StateCode {
    files: Vec<PathBuf>,
    pub hash: u64,
    /// The latest change to any of them.
    newest: Option<SystemTime>,
}

fn changed(file: &Path) -> Option<SystemTime> {
    file.metadata().and_then(|m| m.modified()).ok()
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// The Rust sources under `dir`, its tests left out.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            out.push(path);
        }
    }
}

/// Whether the manifest `text` names `snapshot` as a dependency.
fn depends_on_snapshot(text: &str) -> bool {
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix("snapshot"))
        .any(|rest| rest.trim_start().starts_with(['=', '.']))
}

impl StateCode {
    /// Read the checkout at `root`. It opens every source of the game's
    /// crates, so it runs beside the build, on its own thread.
    pub fn read(root: &Path) -> StateCode {
        let mut kept: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for group in folders(&root.join("crates")) {
            let game = !NOT_THE_GAME.iter().any(|g| group.ends_with(g));
            for krate in folders(&group) {
                let manifest = std::fs::read_to_string(krate.join("Cargo.toml")).unwrap_or_default();
                let whole = krate.ends_with("snapshot") || depends_on_snapshot(&manifest);
                if !whole && !game {
                    continue;
                }
                let mut files = Vec::new();
                sources(&krate.join("src"), &mut files);
                for file in files {
                    let Ok(bytes) = std::fs::read(&file) else { continue };
                    if whole || std::str::from_utf8(&bytes).is_ok_and(|text| text.contains(SECTION)) {
                        kept.push((file, bytes));
                    }
                }
            }
        }
        kept.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for (file, bytes) in &kept {
            file.strip_prefix(root).unwrap_or(file).hash(&mut hash);
            bytes.hash(&mut hash);
        }
        StateCode {
            hash: hash.finish(),
            newest: kept.iter().filter_map(|(f, _)| changed(f)).max(),
            files: kept.into_iter().map(|(f, _)| f).collect(),
        }
    }

    /// Whether none of them was changed after `then`.
    pub fn older_than(&self, then: SystemTime) -> bool {
        self.newest.is_none_or(|t| t <= then)
    }

    /// Whether they are still as they were read, at `since` or later.
    pub fn unchanged_since(&self, since: SystemTime) -> bool {
        self.files.iter().all(|f| changed(f).is_some_and(|t| t <= since))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, text: &str) {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    #[test]
    fn only_the_code_that_writes_state_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "crates/runtime/snapshot/Cargo.toml", "[package]\nname = \"snapshot\"\n");
        write(root, "crates/runtime/snapshot/src/lib.rs", "pub struct Header;\n");
        write(root, "crates/runtime/kernel/Cargo.toml", "[dependencies]\nsnapshot = { path = \"../snapshot\" }\n");
        write(root, "crates/runtime/kernel/src/thread.rs", "struct Thread;\n");
        write(root, "crates/engine/sky/Cargo.toml", "[dependencies]\nsnapshot-test = \"1\"\n");
        write(root, "crates/engine/sky/src/lib.rs", "fn draw() {}\n");
        write(root, "crates/engine/sky/src/kept.rs", "b.snapshot(hooks::SnapshotPolicy::section(a, b));\n");
        write(root, "crates/apps/window/Cargo.toml", "");
        write(root, "crates/apps/window/src/lib.rs", "// SnapshotPolicy::section\n");
        let read = || StateCode::read(root).hash;
        let was = read();

        write(root, "crates/engine/sky/src/lib.rs", "fn draw() { sun() }\n");
        write(root, "crates/runtime/kernel/src/tests.rs", "#[test] fn t() {}\n");
        write(root, "crates/apps/window/src/lib.rs", "// SnapshotPolicy::section, more\n");
        assert_eq!(read(), was, "an engine edit, a test and an app are no saved state");

        for (file, text) in [
            ("crates/engine/sky/src/kept.rs", "b.snapshot(hooks::SnapshotPolicy::section(a, c));\n"),
            ("crates/runtime/kernel/src/thread.rs", "struct Thread(u8);\n"),
            ("crates/runtime/snapshot/src/lib.rs", "pub struct Header(u8);\n"),
            ("crates/runtime/kernel/src/new.rs", "struct New;\n"),
        ] {
            let was = read();
            write(root, file, text);
            assert_ne!(read(), was, "{file}");
        }
    }

    #[test]
    fn a_change_during_the_build_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "crates/runtime/snapshot/src/lib.rs", "pub struct Header;\n");
        let code = StateCode::read(root);
        let read = SystemTime::now();
        assert!(code.unchanged_since(read) && code.older_than(read));
        let file = std::fs::File::options().write(true).open(root.join("crates/runtime/snapshot/src/lib.rs")).unwrap();
        file.set_modified(read + std::time::Duration::from_secs(5)).unwrap();
        assert!(!code.unchanged_since(read));
        std::fs::remove_file(root.join("crates/runtime/snapshot/src/lib.rs")).unwrap();
        assert!(!code.unchanged_since(read), "one that is gone has changed");
    }
}
