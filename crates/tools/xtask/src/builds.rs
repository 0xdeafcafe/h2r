//! `cargo xtask prune --builds`: the sweep of the Builds volume's targets
//! (docs/dev/build-speed.md, "The Builds volume").
//!
//! Every directory in the targets root is one of two things:
//!
//! - an orphan, with no worktree whose `target` link or name resolves to it
//!   and not the main checkout's: removed whole with `scripts/clean-build-dir`,
//!   which skips anything a process has open;
//! - a worktree's target that nothing has written for twelve hours and no
//!   process has open: removed whole too (the next build there starts from
//!   the cache); the main checkout's target never is;
//! - a live target: its superseded workspace units go (`superseded.rs`), and
//!   each `<profile>/incremental.kache-auto` and `<profile>/incremental`
//!   whose newest file is over six hours old and which no process has open
//!   goes too (three days for Studio's rebuild profile,
//!   `incremental.kache-preserved`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use anyhow::{Result, bail};

use crate::superseded;
use crate::workspace::Workspace;

/// Where each worktree's target lives.
const ROOT: &str = "/Volumes/Builds/targets/h2recomp";
/// The name the main checkout's target has.
const MAIN: &str = "main";
/// An incremental directory with a file newer than this is in use.
const INCREMENTAL_MIN_AGE: Duration = Duration::from_secs(6 * 3600);
/// A worktree's target with no file newer than this is idle and goes whole.
const TARGET_MIN_AGE: Duration = Duration::from_secs(12 * 3600);
/// The state of Studio's rebuild profile is kept over a night: with none,
/// the first edit of a day compiles every crate above it from nothing.
const PRESERVED_MIN_AGE: Duration = Duration::from_secs(3 * 24 * 3600);

/// The incremental directories of a profile directory, and how long each
/// is kept idle. The last is `KACHE_PRESERVE_INCREMENTAL`'s.
const INCREMENTAL: [(&str, Duration); 3] = [
    ("incremental.kache-auto", INCREMENTAL_MIN_AGE),
    ("incremental", INCREMENTAL_MIN_AGE),
    ("incremental.kache-preserved", PRESERVED_MIN_AGE),
];

/// The worktree paths in `git worktree list --porcelain`, main checkout first.
fn worktrees(porcelain: &str) -> Vec<PathBuf> {
    porcelain.lines().filter_map(|l| l.strip_prefix("worktree ")).map(PathBuf::from).collect()
}

/// The names under `root` that a worktree's target resolves to. A worktree's
/// `target` link names it; with no link, the hook's rule does: the directory's
/// last component. `main` is always live (the main checkout's).
fn live_names(worktrees: &[PathBuf], root: &Path, read_link: impl Fn(&Path) -> Option<PathBuf>) -> BTreeSet<String> {
    let mut live = BTreeSet::new();
    live.insert(MAIN.to_owned());
    for (i, wt) in worktrees.iter().enumerate() {
        let linked = read_link(&wt.join("target")).and_then(|t| {
            let rel = t.strip_prefix(root).ok()?;
            Some(rel.components().next()?.as_os_str().to_string_lossy().into_owned())
        });
        if let Some(n) = linked {
            live.insert(n);
        } else if i > 0 {
            if let Some(n) = wt.file_name() {
                live.insert(n.to_string_lossy().into_owned());
            }
        }
    }
    live
}

/// Removes (or, with `dry_run`, counts) the stale, idle incremental
/// directories of one profile directory. Returns the bytes freed.
pub(crate) fn prune_incremental(profile: &Path, now: SystemTime, dry_run: bool) -> u64 {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/clean-build-dir");
    let mut inc = 0;
    for (n, min_age) in INCREMENTAL {
        let i = profile.join(n);
        if i.is_dir() && stale_and_idle(&i, now, min_age, is_open) {
            let (_, freed) = superseded::sizes(&i);
            if dry_run || clean(&script, &i) {
                inc += freed;
            }
        }
    }
    inc
}

/// Whether `name` is a directory being deleted by `clean-build-dir`.
fn deleting(name: &str) -> bool {
    name.contains(".deleting.")
}

/// The directories of `root` no worktree owns.
fn orphans(root: &Path, live: &BTreeSet<String>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            !live.contains(&n) && !deleting(&n)
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// True when some file under `dir` has a modification time after `cutoff`.
fn any_newer(dir: &Path, cutoff: SystemTime) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    for e in rd.flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
        if m.modified().map(|t| t > cutoff).unwrap_or(false) {
            return true;
        }
        if m.is_dir() && any_newer(&e.path(), cutoff) {
            return true;
        }
    }
    false
}

/// Whether a directory (an incremental one, or a whole target) goes: it and everything in it is older
/// than `min_age`, and nothing has it open. `open` is asked last, since it
/// is the slow check.
fn stale_and_idle(dir: &Path, now: SystemTime, min_age: Duration, open: impl FnOnce(&Path) -> bool) -> bool {
    let cutoff = now.checked_sub(min_age).unwrap_or(SystemTime::UNIX_EPOCH);
    let own_new = std::fs::metadata(dir).and_then(|m| m.modified()).map(|t| t > cutoff).unwrap_or(true);
    !own_new && !any_newer(dir, cutoff) && !open(dir)
}

/// Whether any process has a file open under `dir` (`lsof +D`).
fn is_open(dir: &Path) -> bool {
    match Command::new("lsof").arg("+D").arg(dir).output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).lines().count() > 1,
        // With no answer, assume it is in use.
        Err(_) => true,
    }
}

/// Removes `dir` with `scripts/clean-build-dir`, which refuses a dir that is
/// open; true when it removed it.
fn clean(script: &Path, dir: &Path) -> bool {
    match Command::new(script).arg(dir).output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).lines().any(|l| l.starts_with("removed:")),
        Err(_) => false,
    }
}

fn mib(b: u64) -> u64 {
    b >> 20
}

/// The directories of a target that hold an incremental directory: its
/// profile directories, including those under a target triple.
fn incremental_parents(target: &Path) -> Vec<PathBuf> {
    let has = |p: &Path| INCREMENTAL.iter().any(|(n, _)| p.join(n).is_dir());
    let subdirs = |d: &Path| -> Vec<PathBuf> { std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect() };
    let mut v = Vec::new();
    for p in subdirs(target) {
        if has(&p) {
            v.push(p);
        } else {
            v.extend(subdirs(&p).into_iter().filter(|q| has(q)));
        }
    }
    v.sort();
    v
}

/// `cargo xtask prune --builds [--dry-run] [ROOT]`.
pub(crate) fn cmd(ws: &Workspace, root: Option<&Path>, dry_run: bool) -> Result<bool> {
    let root = root.map(Path::to_owned).unwrap_or_else(|| PathBuf::from(ROOT));
    if !root.is_dir() {
        bail!("{} is not a directory", root.display());
    }
    let script = ws.root.join("scripts/clean-build-dir");
    let out = Command::new("git").args(["worktree", "list", "--porcelain"]).current_dir(&ws.root).output()?;
    let wts = worktrees(&String::from_utf8_lossy(&out.stdout));
    if wts.is_empty() {
        bail!("git worktree list named no worktree; not sweeping");
    }
    let live = live_names(&wts, &root, |p| std::fs::read_link(p).ok());
    let packages: BTreeSet<String> = ws.packages.keys().cloned().collect();
    let keep = superseded::keep_hashes(&[]);
    let now = SystemTime::now();
    let verb = if dry_run { "would free" } else { "freed" };
    let mut total = 0u64;
    let orphaned: BTreeSet<PathBuf> = orphans(&root, &live).into_iter().collect();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    for d in dirs {
        let name = d.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if deleting(&name) {
            continue;
        }
        if orphaned.contains(&d) {
            let (_, freed) = superseded::sizes(&d);
            if dry_run || clean(&script, &d) {
                total += freed;
                println!("{name}: orphan, {verb} {} MiB", mib(freed));
            } else {
                println!("{name}: orphan, in use, kept ({} MiB)", mib(freed));
            }
            continue;
        }
        if name != MAIN && stale_and_idle(&d, now, TARGET_MIN_AGE, is_open) {
            let (_, freed) = superseded::sizes(&d);
            if dry_run || clean(&script, &d) {
                total += freed;
                println!("{name}: idle 12 h, {verb} {} MiB", mib(freed));
                continue;
            }
        }
        let (mut sup, mut inc, mut busy) = (0u64, 0u64, 0usize);
        for p in superseded::profile_dirs(&d) {
            let r = superseded::prune_profile(&p, &packages, &keep, dry_run, superseded::Retention::Normal);
            sup += r.freed;
            busy += r.busy.len();
        }
        for p in incremental_parents(&d) {
            inc += prune_incremental(&p, now, dry_run);
        }
        total += sup + inc;
        let note = if busy > 0 { format!(" ({busy} profiles locked by cargo, skipped)") } else { String::new() };
        println!("{name}: superseded {} MiB, incremental {} MiB{note}", mib(sup), mib(inc));
    }
    println!("{verb} {} MiB in total", mib(total));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("xtask-builds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn set(path: &Path, ago: Duration) {
        let f = std::fs::File::open(path).unwrap();
        f.set_modified(SystemTime::now() - ago).unwrap();
    }

    #[test]
    fn orphans_are_the_dirs_no_worktree_owns() {
        let root = tmp("orphans");
        for n in ["main", "lane-a", "renamed-target", "gone", "x.deleting.5"] {
            std::fs::create_dir_all(root.join(n)).unwrap();
        }
        std::fs::write(root.join("prune.log"), "").unwrap();
        let wts = worktrees("worktree /r/h2recomp\nHEAD abc\n\nworktree /r/h2recomp/.claude/worktrees/lane-a\nbranch x\n\nworktree /r/other/lane-b\n");
        let links: BTreeMap<PathBuf, PathBuf> = [(PathBuf::from("/r/other/lane-b/target"), root.join("renamed-target"))].into();
        let live = live_names(&wts, &root, |p| links.get(p).cloned());
        let got: Vec<String> = orphans(&root, &live).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(got, ["gone"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_link_outside_the_root_falls_back_to_the_name() {
        let live = live_names(&worktrees("worktree /m\n\nworktree /w/lane\n"), Path::new("/b"), |_| Some(PathBuf::from("/elsewhere/t")));
        assert_eq!(live.into_iter().collect::<Vec<_>>(), ["lane", "main"]);
    }

    #[test]
    fn incremental_goes_only_when_old_and_idle() {
        let now = SystemTime::now();
        let six = INCREMENTAL_MIN_AGE;
        let make = |name: &str, file_age: Duration| {
            let d = tmp(name).join("incremental.kache-auto");
            std::fs::create_dir_all(d.join("sub")).unwrap();
            let f = d.join("sub/f");
            std::fs::write(&f, "x").unwrap();
            set(&f, file_age);
            set(&d.join("sub"), Duration::from_secs(8 * 3600));
            set(&d, Duration::from_secs(8 * 3600));
            d
        };
        let old = make("old", Duration::from_secs(7 * 3600));
        assert!(stale_and_idle(&old, now, six, |_| false));
        assert!(!stale_and_idle(&old, now, six, |_| true), "open files keep it");
        let fresh = make("fresh", Duration::from_secs(3600));
        assert!(!stale_and_idle(&fresh, now, six, |_| panic!("not asked when it is fresh")));
        for d in [old, fresh] {
            let _ = std::fs::remove_dir_all(d.parent().unwrap());
        }
    }
}
