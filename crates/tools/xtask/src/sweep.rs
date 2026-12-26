//! `cargo xtask prune --target <dir>`: the fast sweep of one target
//! directory after a build (docs/dev/build-speed.md, "After every build").
//!
//! Per `debug`/`release` directory, holding cargo's build lock on it (a
//! held lock skips the directory, so nothing is deleted under a running
//! build):
//!
//! 1. the superseded workspace units (`superseded.rs`);
//! 2. test executables a newer build replaced: a `deps/<stem>-<hash>`
//!    executable whose hash has no `.fingerprint/<package>-<hash>` is the
//!    leftover of a unit cargo no longer knows, with its `.d` and `.dSYM`;
//! 3. `.dSYM` bundles with no executable beside them, in `deps` and in the
//!    profile directory;
//! 4. each `incremental.kache-auto` and `incremental` that nothing wrote
//!    in six hours, and `incremental.kache-preserved` in three days, and no
//!    process has open (`builds.rs`).
//!
//! The newest build's executables always have a fingerprint, so they stay.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::prune::stem_hash;
use crate::superseded::{self, Outcome};

/// The hashes of every unit in `profile/.fingerprint`.
fn fingerprint_hashes(profile: &Path) -> BTreeSet<String> {
    std::fs::read_dir(profile.join(".fingerprint"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| stem_hash(&n).map(|(_, h)| h.to_owned()))
        .collect()
}

/// Of the entry names in one `deps` directory, the executables no unit
/// owns, with their `.d` and `.dSYM` entries: a `<stem>-<hash>` with no
/// extension (not a `lib` file) whose hash is not in `known` or `keep`.
pub fn orphan_executables<'a>(names: impl IntoIterator<Item = &'a str>, known: &BTreeSet<String>, keep: &BTreeSet<String>) -> Vec<String> {
    let names: Vec<&str> = names.into_iter().collect();
    let mut out = Vec::new();
    for n in &names {
        let Some((stem, hash)) = stem_hash(n) else { continue };
        if stem.starts_with("lib") || known.contains(hash) || keep.contains(hash) {
            continue;
        }
        out.push((*n).to_owned());
        for ext in [".d", ".dSYM"] {
            let e = format!("{n}{ext}");
            if names.contains(&e.as_str()) {
                out.push(e);
            }
        }
    }
    out.sort();
    out
}

/// The `.dSYM` bundles among `names` whose executable is not among them.
pub fn dsyms_without_executable<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let names: Vec<&str> = names.into_iter().collect();
    let mut out: Vec<String> = names
        .iter()
        .filter(|n| n.strip_suffix(".dSYM").is_some_and(|exe| !exe.is_empty() && !names.contains(&exe)))
        .map(|n| (*n).to_owned())
        .collect();
    out.sort();
    out
}

fn names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}

fn size(p: &Path) -> u64 {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| size(&e.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn remove(p: &Path) -> u64 {
    let n = size(p);
    let gone = match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p).is_ok(),
        Ok(_) => std::fs::remove_file(p).is_ok(),
        Err(_) => false,
    };
    if gone { n } else { 0 }
}

/// What the file-level pass of one profile deleted (or would).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub entries: usize,
    pub bytes: u64,
    /// Skipped: cargo holds its lock.
    pub busy: bool,
}

/// Rules 2 and 3 for one profile directory, under cargo's lock.
pub fn prune_files(profile: &Path, keep: &BTreeSet<String>, dry_run: bool) -> Files {
    let mut f = Files::default();
    let _lock = if dry_run {
        None
    } else {
        match superseded::lock(profile) {
            Some(l) => Some(l),
            None => {
                f.busy = true;
                return f;
            }
        }
    };
    let known = fingerprint_hashes(profile);
    let deps = profile.join("deps");
    let mut doomed: Vec<PathBuf> =
        orphan_executables(names(&deps).iter().map(String::as_str), &known, keep).into_iter().map(|n| deps.join(n)).collect();
    for dir in [deps.clone(), profile.to_owned()] {
        let extra: Vec<PathBuf> = dsyms_without_executable(names(&dir).iter().map(String::as_str))
            .into_iter()
            .map(|n| dir.join(n))
            .filter(|p| !doomed.contains(p))
            .collect();
        doomed.extend(extra);
    }
    for p in doomed {
        f.entries += 1;
        f.bytes += if dry_run { size(&p) } else { remove(&p) };
    }
    f
}

/// The full sweep of one target directory: the superseded units, the
/// other entries, and the bytes of incremental directories freed.
pub fn sweep(target: &Path, packages: &BTreeSet<String>, dry_run: bool, retention: superseded::Retention) -> (Outcome, Files, u64) {
    let keep = superseded::keep_hashes(&[]);
    let (mut sup, mut files, mut inc) = (Outcome::default(), Files::default(), 0u64);
    let now = SystemTime::now();
    for p in superseded::profile_dirs(target) {
        sup.merge(superseded::prune_profile(&p, packages, &keep, dry_run, retention));
        let f = prune_files(&p, &keep, dry_run);
        files.entries += f.entries;
        files.bytes += f.bytes;
        if !f.busy {
            inc += crate::builds::prune_incremental(&p, now, dry_run);
        }
    }
    (sup, files, inc)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0123456789abcdef";
    const B: &str = "fedcba9876543210";

    fn set(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn executables_without_a_unit_go_with_their_companions() {
        let names = [
            format!("engine-{A}"),
            format!("engine-{B}"),
            format!("engine-{B}.d"),
            format!("engine-{B}.dSYM"),
            format!("libengine-{B}.rlib"),
            format!("libengine-{B}"),
            format!("engine-{A}.d"),
            "engine-notahash".to_owned(),
        ];
        let got = orphan_executables(names.iter().map(String::as_str), &set(&[A]), &set(&[]));
        assert_eq!(got, vec![format!("engine-{B}"), format!("engine-{B}.d"), format!("engine-{B}.dSYM")]);
        let kept = orphan_executables(names.iter().map(String::as_str), &set(&[A]), &set(&[B]));
        assert!(kept.is_empty(), "a named hash is never an orphan");
    }

    #[test]
    fn a_bundle_goes_only_without_its_executable() {
        let names = ["a-1.dSYM", "a-1", "b-2.dSYM", ".dSYM", "c"];
        assert_eq!(dsyms_without_executable(names), vec!["b-2.dSYM".to_owned()]);
    }

    fn fixture(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("xtask-sweep-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = d.join("debug");
        std::fs::create_dir_all(p.join(format!(".fingerprint/engine-{A}"))).unwrap();
        std::fs::create_dir_all(p.join(format!("deps/engine-{B}.dSYM/Contents"))).unwrap();
        std::fs::create_dir_all(p.join("deps/solo-1111111111111111.dSYM")).unwrap();
        for n in [format!("engine-{A}"), format!("engine-{B}"), format!("libengine-{B}.rlib")] {
            std::fs::write(p.join("deps").join(n), b"xx").unwrap();
        }
        std::fs::write(p.join(format!("deps/engine-{B}.dSYM/Contents/dwarf")), b"yyy").unwrap();
        p
    }

    #[test]
    fn the_newest_builds_files_stay_on_disk() {
        let p = fixture("disk");
        let f = prune_files(&p, &set(&[]), true);
        assert_eq!((f.entries, f.bytes), (3, 2 + 3), "a dry run counts engine-B, its bundle and the lone bundle");
        assert!(p.join(format!("deps/engine-{B}")).exists());
        let f = prune_files(&p, &set(&[]), false);
        assert_eq!(f.entries, 3);
        assert!(p.join(format!("deps/engine-{A}")).exists());
        assert!(p.join(format!("deps/libengine-{B}.rlib")).exists());
        assert!(!p.join(format!("deps/engine-{B}")).exists());
        assert!(!p.join(format!("deps/engine-{B}.dSYM")).exists());
        assert!(!p.join("deps/solo-1111111111111111.dSYM").exists());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_profile_cargo_holds_is_left_alone() {
        let p = fixture("busy");
        let held = std::fs::File::options().read(true).write(true).create(true).truncate(false).open(p.join(".cargo-lock")).unwrap();
        held.lock().unwrap();
        let f = prune_files(&p, &set(&[]), false);
        assert!(f.busy && f.entries == 0);
        assert!(p.join(format!("deps/engine-{B}")).exists());
        drop(held);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
