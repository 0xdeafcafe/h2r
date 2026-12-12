//! Cleanup inside the lab's private Cargo target. The host activity lock
//! serialises jobs. Check Cargo's own locks too, including after a failed
//! build where a child process might still be running.

use super::*;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;

#[derive(Default)]
pub(super) struct Usage {
    pub(super) bytes: u64,
    // Only the last link to a file releases its storage. A link may also
    // live in a different profile or in the compiler cache.
    removable: u64,
}

pub(super) fn usage(dir: &Path) -> Result<Usage> {
    fn visit(dir: &Path, seen: &mut HashMap<(u64, u64), u64>, total: &mut Usage) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                visit(&entry.path(), seen, total)?;
            } else if meta.is_file() {
                let links = if meta.nlink() > 1 {
                    let count = seen.entry((meta.dev(), meta.ino())).or_default();
                    *count += 1;
                    *count
                } else {
                    1
                };
                if links == 1 {
                    total.bytes = total.bytes.saturating_add(meta.len());
                }
                if links == meta.nlink() {
                    total.removable = total.removable.saturating_add(meta.len());
                }
            }
        }
        Ok(())
    }
    let mut total = Usage::default();
    visit(dir, &mut HashMap::new(), &mut total)?;
    Ok(total)
}

pub(super) enum Goal {
    Limit(u64),
    Floor(u64),
    Clear,
}

/// Accept both Cargo's original lock and its separate build/artifact locks.
/// Never create a file or follow a link while probing a directory.
fn lock_dir(dir: &Path, held: &mut Vec<File>) -> Result<()> {
    for name in [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"] {
        let path = dir.join(name);
        let lock = match File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            other => other.with_context(|| format!("opening {}", path.display()))?,
        };
        ensure!(
            lock.metadata()?.is_file(),
            "invalid lock {}",
            path.display()
        );
        lock.try_lock()
            .with_context(|| format!("Cargo lock {}", path.display()))?;
        held.push(lock);
    }
    Ok(())
}

/// Cargo may not notice individual missing build-script outputs. Evict
/// whole inactive profiles oldest first, then disposable incremental state
/// of the requested profile. Keep its dependencies and fingerprints together.
/// Derive all paths from real child directories, never from the job's input.
fn candidates(dir: &Path, profile: &str, held: &mut Vec<File>) -> Result<Vec<PathBuf>> {
    lock_dir(dir, held)?;
    let current = match profile {
        "dev" | "test" => "debug",
        "bench" => "release",
        name => name,
    };
    let mut inactive = Vec::new();
    let mut incremental = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        let before = held.len();
        lock_dir(&path, held)?;
        if entry.file_name() == current {
            for name in ["incremental.kache-auto", "incremental"] {
                let sub = path.join(name);
                if fs::symlink_metadata(&sub).is_ok_and(|m| m.is_dir()) {
                    incremental.push(sub);
                }
            }
        } else if held.len() > before
            || matches!(
                entry.file_name().to_str(),
                Some("release" | "debug" | "play")
            )
        {
            inactive.push((entry.metadata()?.modified()?, path));
        }
    }
    inactive.sort();
    Ok(inactive
        .into_iter()
        .map(|(_, path)| path)
        .chain(incremental)
        .collect())
}

pub(super) fn trim(
    dir: &Path,
    profile: &str,
    goal: Goal,
    free: &mut impl FnMut() -> Option<u64>,
    log: &mut impl Write,
) -> Result<u64> {
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        other => ensure!(other?.is_dir(), "{} isn't a directory", dir.display()),
    }
    let mut held = Vec::new();
    let paths = match candidates(dir, profile, &mut held) {
        Ok(paths) => paths,
        Err(err) => {
            writeln!(log, "lab: skipping Cargo target cleanup: {err:#}")?;
            return Ok(0);
        }
    };
    let mut freed = 0u64;
    let mut remaining = usage(dir)?;
    if !matches!(goal, Goal::Clear) {
        for path in paths {
            if matches!(goal, Goal::Limit(limit) if remaining.bytes <= limit) {
                return Ok(freed);
            }
            let part = usage(&path)?;
            writeln!(
                log,
                "lab: removing {} ({} bytes)",
                path.display(),
                part.removable
            )?;
            fs::remove_dir_all(&path)?;
            freed = freed.saturating_add(part.removable);
            if matches!(goal, Goal::Floor(floor) if free().is_none_or(|n| n >= floor)) {
                return Ok(freed);
            }
            // A link outside this subtree may or may not be inside the target.
            if part.bytes != part.removable {
                remaining = usage(dir)?;
            } else {
                remaining.bytes = remaining.bytes.saturating_sub(part.bytes);
                remaining.removable = remaining.removable.saturating_sub(part.removable);
            }
        }
        if matches!(goal, Goal::Limit(limit) if remaining.bytes <= limit) {
            return Ok(freed);
        }
    }
    writeln!(
        log,
        "lab: clearing Cargo target ({} bytes)",
        remaining.removable
    )?;
    fs::remove_dir_all(dir)?;
    fs::create_dir(dir)?;
    Ok(freed.saturating_add(remaining.removable))
}
